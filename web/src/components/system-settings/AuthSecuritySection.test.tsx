import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppConfig } from '../../types';
import { makeConfig } from '../../test/fixtures';
import { AuthSecuritySection } from './AuthSecuritySection';

describe('AuthSecuritySection', () => {
  afterEach(() => {
    localStorage.clear();
  });

  it('updates auth fields, masks secrets, regenerates API token, and reveals conditional SSL inputs', async () => {
    const user = userEvent.setup();
    const uuidSpy = vi
      .spyOn(crypto, 'randomUUID')
      .mockReturnValue('11111111-2222-4333-8444-555555555555');
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return <AuthSecuritySection draft={draft} onChange={setDraft} />;
    }

    try {
      const { container } = render(<Harness />);

      const switches = screen.getAllByRole('switch');
      // 0: 登录密码鉴权, 1: 限制域名访问, 2: 启用内置 SSL
      expect(screen.queryByLabelText('SSL 证书路径')).not.toBeInTheDocument();

      await user.click(switches[0]);
      await user.click(switches[1]);

      const usernameInput = screen.getByLabelText('管理员账号');
      await user.clear(usernameInput);
      await user.type(usernameInput, 'root_admin');

      const secretInputs = screen.getAllByPlaceholderText('留空保持不变');
      expect(secretInputs[0]).toHaveAttribute('type', 'password');
      expect(secretInputs[1]).toHaveAttribute('type', 'password');
      await user.type(secretInputs[0], 'S3cr3t!');

      // Regenerate API Bearer Token
      await user.click(screen.getByRole('button', { name: '重新生成' }));
      expect(latest.auth.api_token).toBe('11111111-2222-4333-8444-555555555555');

      // Enable built-in SSL to reveal cert and key fields
      await user.click(switches[2]);
      await user.type(screen.getByLabelText('SSL 证书路径'), '/etc/ssl/cert.pem');
      await user.type(screen.getByLabelText('SSL 私钥路径'), '/etc/ssl/key.pem');

      expect(latest.auth).toEqual({
        enabled: true,
        username: 'root_admin',
        password: 'S3cr3t!',
        api_token: '11111111-2222-4333-8444-555555555555',
      });
      expect(latest.server).toMatchObject({
        restrict_to_domain: true,
        ssl_enabled: true,
        ssl_cert_path: '/etc/ssl/cert.pem',
        ssl_key_path: '/etc/ssl/key.pem',
      });

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      uuidSpy.mockRestore();
    }
  });

  it('supports arrow-key navigation, single-Tab-stop grouping, fieldset legends, and passes axe for theme and brand icon selectors', async () => {
    const user = userEvent.setup();
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return <AuthSecuritySection draft={draft} onChange={setDraft} />;
    }

    const { container } = render(<Harness />);

    const themeFieldset = screen.getByRole('group', { name: '界面主题配色' });
    const brandFieldset = screen.getByRole('group', { name: '品牌图标风格' });
    expect(themeFieldset.tagName).toBe('FIELDSET');
    expect(brandFieldset.tagName).toBe('FIELDSET');

    const themeRadios = within(themeFieldset).getAllByRole('radio');
    const brandRadios = within(brandFieldset).getAllByRole('radio');
    expect(themeRadios).toHaveLength(4);
    expect(brandRadios).toHaveLength(4);

    for (const radio of themeRadios) {
      expect(radio.tagName).toBe('INPUT');
      expect(radio).toHaveAttribute('type', 'radio');
      expect(radio).toHaveAttribute('name', 'system_theme_preset');
      expect(radio).toHaveClass('sr-only');
      expect(radio.closest('label')).toHaveClass('relative');
      expect(radio.closest('label')?.className).toContain('has-[:focus-visible]:');
    }

    for (const radio of brandRadios) {
      expect(radio.tagName).toBe('INPUT');
      expect(radio).toHaveAttribute('type', 'radio');
      expect(radio).toHaveAttribute('name', 'system_brand_icon_preset');
      expect(radio).toHaveClass('sr-only');
      expect(radio.closest('label')).toHaveClass('relative');
      expect(radio.closest('label')?.className).toContain('has-[:focus-visible]:');
    }

    // First Tab stop enters the tooltip button, next enters the checked theme radio
    const fogRadio = within(themeFieldset).getByRole('radio', { name: '浅灰白' });
    const mistRadio = within(themeFieldset).getByRole('radio', { name: '柔雾白' });
    const carbonRadio = within(themeFieldset).getByRole('radio', { name: '深邃炭' });
    expect(fogRadio).toBeChecked();

    fogRadio.focus();
    expect(fogRadio).toHaveFocus();

    await user.keyboard('{ArrowRight}');
    expect(mistRadio).toHaveFocus();
    expect(mistRadio).toBeChecked();
    expect(document.documentElement.getAttribute('data-theme')).toBe('mist-light');

    await user.keyboard('{ArrowDown}');
    expect(carbonRadio).toHaveFocus();
    expect(carbonRadio).toBeChecked();
    expect(document.documentElement.getAttribute('data-theme')).toBe('carbon-dark');

    // Tabbing out of the theme radio group skips the remaining theme radios
    await user.tab();
    expect(themeRadios).not.toContain(document.activeElement);

    // Advance into the brand icon radio group (skipping its FormRow tooltip button)
    const emeraldBrandRadio = within(brandFieldset).getByRole('radio', { name: '翡翠阶梯流' });
    const loopBrandRadio = within(brandFieldset).getByRole('radio', { name: '几何双折环' });
    if (document.activeElement !== emeraldBrandRadio) {
      await user.tab();
    }
    expect(emeraldBrandRadio).toHaveFocus();
    expect(emeraldBrandRadio).toBeChecked();

    await user.keyboard('{ArrowRight}');
    expect(loopBrandRadio).toHaveFocus();
    expect(loopBrandRadio).toBeChecked();
    expect(latest.server.brand_icon).toBe('monochrome-loop');

    // Tabbing out of the brand icon group skips the remaining brand icon radios
    await user.tab();
    expect(brandRadios).not.toContain(document.activeElement);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
