import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppConfig } from '../../types/config';
import { getToasts } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import { AuthSecuritySection } from './AuthSecuritySection';

describe('AuthSecuritySection', () => {
  afterEach(() => {
    localStorage.clear();
  });

  it('updates auth fields, masks secrets, regenerates API token, and omits built-in SSL inputs', async () => {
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
      expect(switches).toHaveLength(2);
      expect(screen.queryByText('启用内置 SSL')).not.toBeInTheDocument();
      expect(screen.queryByLabelText('SSL 证书路径')).not.toBeInTheDocument();
      expect(screen.queryByLabelText('SSL 私钥路径')).not.toBeInTheDocument();

      await user.click(switches[0]);
      await user.click(switches[1]);

      const usernameInput = screen.getByLabelText('管理员账号');
      expect(usernameInput).toBeRequired();
      await user.clear(usernameInput);
      await user.type(usernameInput, 'root_admin');

      const secretInputs = screen.getAllByPlaceholderText('留空保持不变');
      expect(secretInputs[0]).toHaveAttribute('type', 'password');
      expect(secretInputs[1]).toHaveAttribute('type', 'password');
      await user.type(secretInputs[0], 'S3cr3t!');

      // Regenerate API Bearer Token
      await user.click(screen.getByRole('button', { name: '重新生成' }));
      expect(latest.auth.api_token).toBe('11111111-2222-4333-8444-555555555555');

      expect(latest.auth).toEqual({
        enabled: true,
        username: 'root_admin',
        password: 'S3cr3t!',
        api_token: '11111111-2222-4333-8444-555555555555',
      });
      expect(latest.server).toMatchObject({
        restrict_to_domain: true,
      });

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      uuidSpy.mockRestore();
    }
  });

  it('defaults to system mode with separate daytime/nighttime preset selectors and passes axe', async () => {
    const user = userEvent.setup();
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return <AuthSecuritySection draft={draft} onChange={setDraft} />;
    }

    const { container } = render(<Harness />);

    const themeFieldset = screen.getByRole('group', { name: '界面主题配色' });
    expect(themeFieldset.tagName).toBe('FIELDSET');

    const systemBtn = within(themeFieldset).getByRole('button', { name: '跟随系统' });
    const fixedBtn = within(themeFieldset).getByRole('button', { name: '固定主题' });
    expect(systemBtn).toHaveAttribute('aria-pressed', 'true');
    expect(fixedBtn).toHaveAttribute('aria-pressed', 'false');
    expect(within(themeFieldset).getByText('当前系统：日间')).toBeInTheDocument();

    const dayGroup = within(themeFieldset).getByRole('group', { name: '日间预设' });
    const nightGroup = within(themeFieldset).getByRole('group', { name: '夜间预设' });
    expect(within(dayGroup).getByText('当前生效')).toBeInTheDocument();
    expect(within(nightGroup).queryByText('当前生效')).not.toBeInTheDocument();

    const mistRadio = within(dayGroup).getByRole('radio', { name: '柔雾白' });
    await user.click(mistRadio);
    expect(mistRadio).toBeChecked();
    expect(document.documentElement.getAttribute('data-theme')).toBe('mist-light');
    expect(localStorage.getItem('strmflow_theme_last_light')).toBe('mist-light');

    const carbonRadio = within(nightGroup).getByRole('radio', { name: '深邃炭' });
    await user.click(carbonRadio);
    expect(carbonRadio).toBeChecked();
    expect(localStorage.getItem('strmflow_theme_last_dark')).toBe('carbon-dark');
    // Still daytime in OS, so active theme stays mist-light
    expect(document.documentElement.getAttribute('data-theme')).toBe('mist-light');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('supports fixed theme mode arrow-key navigation, single-Tab-stop grouping, fieldset legends, and passes axe for theme and brand icon selectors', async () => {
    const user = userEvent.setup();
    localStorage.setItem('strmflow_theme', 'fog-light');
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
    expect(within(themeFieldset).getByRole('button', { name: '固定主题' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );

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

  it('shows nighttime active badge when OS prefers dark scheme and defaults undefined restrict_to_domain to false', async () => {
    const user = userEvent.setup();
    const originalMatchMedia = window.matchMedia;
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: (query: string) => ({
        matches: query === '(prefers-color-scheme: dark)',
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      }),
    });

    try {
      const draft = makeConfig({
        server: {
          ...makeConfig().server,
          restrict_to_domain: undefined as unknown as boolean,
        },
      });
      render(<AuthSecuritySection draft={draft} onChange={vi.fn()} />);

      const themeFieldset = screen.getByRole('group', { name: '界面主题配色' });
      expect(within(themeFieldset).getByText('当前系统：夜间')).toBeInTheDocument();

      const dayGroup = within(themeFieldset).getByRole('group', { name: '日间预设' });
      const nightGroup = within(themeFieldset).getByRole('group', { name: '夜间预设' });
      expect(within(dayGroup).queryByText('当前生效')).not.toBeInTheDocument();
      expect(within(nightGroup).getByText('当前生效')).toBeInTheDocument();

      const graphiteRadio = within(nightGroup).getByRole('radio', { name: '石墨暗' });
      await user.click(graphiteRadio);
      expect(document.documentElement.getAttribute('data-theme')).toBe('soft-graphite');

      const switches = screen.getAllByRole('switch');
      expect(switches[1]).toHaveAttribute('aria-checked', 'false');
    } finally {
      Object.defineProperty(window, 'matchMedia', {
        configurable: true,
        writable: true,
        value: originalMatchMedia,
      });
    }
  });

  it('warns when restrict_to_domain is enabled without public_url and sets username autocomplete', async () => {
    const draft = makeConfig({
      server: {
        ...makeConfig().server,
        public_url: '',
        restrict_to_domain: true,
      },
    });
    const { container } = render(<AuthSecuritySection draft={draft} onChange={vi.fn()} />);

    expect(screen.getByLabelText('管理员账号')).toHaveAttribute('autocomplete', 'username');
    expect(screen.getByText(/尚未配置「公网 HTTPS 域名」/)).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('shows an error toast instead of throwing when Web Crypto is unavailable during token regeneration', async () => {
    const user = userEvent.setup();
    const originalRandomUUID = crypto.randomUUID;
    const originalGetRandomValues = crypto.getRandomValues;
    Object.defineProperty(crypto, 'randomUUID', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    Object.defineProperty(crypto, 'getRandomValues', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    try {
      const onChange = vi.fn();
      render(<AuthSecuritySection draft={makeConfig()} onChange={onChange} />);

      await user.click(screen.getByRole('button', { name: '重新生成' }));
      expect(onChange).not.toHaveBeenCalled();
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('当前浏览器不支持安全随机数生成'),
        })
      );
    } finally {
      Object.defineProperty(crypto, 'randomUUID', {
        configurable: true,
        writable: true,
        value: originalRandomUUID,
      });
      Object.defineProperty(crypto, 'getRandomValues', {
        configurable: true,
        writable: true,
        value: originalGetRandomValues,
      });
    }
  });
});
