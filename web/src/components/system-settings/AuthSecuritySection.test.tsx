import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AppConfig } from '../../types';
import { makeConfig } from '../../test/fixtures';
import { AuthSecuritySection } from './AuthSecuritySection';

describe('AuthSecuritySection', () => {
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
});
