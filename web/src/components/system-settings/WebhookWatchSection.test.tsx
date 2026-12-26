import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AppConfig } from '../../types/config';
import { makeConfig } from '../../test/fixtures';
import { WebhookWatchSection } from './WebhookWatchSection';

describe('WebhookWatchSection', () => {
  it('computes live callback URL, copies it, masks webhook secret, and applies numeric fallbacks', async () => {
    const user = userEvent.setup();
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return <WebhookWatchSection draft={draft} onChange={setDraft} />;
    }

    const { container } = render(<Harness />);

    const callbackInput = screen.getByLabelText('完整回调 URL');
    expect(callbackInput).toHaveAttribute('readonly');
    expect(callbackInput).toHaveValue('https://strm.example.com/gd-webhook');
    expect(screen.getByText(/系统会自动在后台重新注册已启用的 Watch 通道/)).toBeInTheDocument();

    const publicUrl = screen.getByLabelText('公网 HTTPS 域名');
    await user.clear(publicUrl);
    await user.type(publicUrl, 'https://push.example.net///');

    const pathInput = screen.getByLabelText('接收路径');
    await user.clear(pathInput);
    await user.type(pathInput, '//hooks/drive');

    expect(callbackInput).toHaveValue('https://push.example.net/hooks/drive');

    // Copy callback URL to clipboard
    const writeTextSpy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined);
    await user.click(screen.getByRole('button', { name: /复制/ }));
    expect(writeTextSpy).toHaveBeenCalledWith('https://push.example.net/hooks/drive');
    expect(await screen.findByText('已复制')).toBeInTheDocument();

    // Secret input is masked
    const secretInput = screen.getByPlaceholderText('留空保持不变');
    expect(secretInput).toHaveAttribute('type', 'password');
    await user.type(secretInput, 'watch-secret-123');

    // Numeric fallbacks
    const debounceInput = screen.getByLabelText('聚批防抖窗口 (秒)');
    await user.clear(debounceInput);
    expect(latest.server.debounce_seconds).toBe(5);

    const waitInput = screen.getByLabelText('Rclone 刷新后等待 (秒)');
    await user.clear(waitInput);
    expect(latest.server.rclone_wait_seconds).toBe(0);
    await user.type(waitInput, '8');

    const pollInput = screen.getByLabelText('定时轮询间隔 (分钟)');
    await user.clear(pollInput);
    expect(latest.server.fallback_poll_minutes).toBe(15);

    expect(latest.server).toMatchObject({
      public_url: 'https://push.example.net///',
      gd_webhook_path: '//hooks/drive',
      gd_webhook_secret: 'watch-secret-123',
      debounce_seconds: 5,
      rclone_wait_seconds: 8,
      fallback_poll_minutes: 15,
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('supports editing global default OAuth redirect URI and preset buttons', async () => {
    const user = userEvent.setup();
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return <WebhookWatchSection draft={draft} onChange={setDraft} />;
    }

    render(<Harness />);
    const oauthInput = screen.getByLabelText('默认 OAuth 回调地址');
    expect(oauthInput).toHaveValue('');

    await user.type(oauthInput, 'https://gdw.example.com/api/auth/callback');
    expect(latest.server.oauth_redirect_uri).toBe('https://gdw.example.com/api/auth/callback');

    await user.click(screen.getByRole('button', { name: '127.0.0.1 本地' }));
    expect(latest.server.oauth_redirect_uri).toBe('http://127.0.0.1');

    await user.click(screen.getByRole('button', { name: '标准路径' }));
    expect(latest.server.oauth_redirect_uri).toBe('https://strm.example.com/api/oauth/callback');

    await user.click(screen.getByRole('button', { name: '恢复自动' }));
    expect(latest.server.oauth_redirect_uri).toBe('');
  });

  it('defaults undefined rclone_wait_seconds to 5', () => {
    const draft = makeConfig({
      server: {
        ...makeConfig().server,
        rclone_wait_seconds: undefined as unknown as number,
      },
    });

    render(<WebhookWatchSection draft={draft} onChange={vi.fn()} />);

    expect(screen.getByLabelText('Rclone 刷新后等待 (秒)')).toHaveValue(5);
  });

  it('warns on non-HTTPS public_url and invalid OAuth redirect URI', async () => {
    const draft = makeConfig({
      server: {
        ...makeConfig().server,
        public_url: 'http://insecure.example.com',
        oauth_redirect_uri: 'javascript:alert(1)',
      },
    });

    const { container } = render(<WebhookWatchSection draft={draft} onChange={vi.fn()} />);

    expect(
      screen.getByText(/Google Push Watch 仅支持有效的 https:\/\/ 公网域名/)
    ).toBeInTheDocument();
    expect(
      screen.getByText(/OAuth 回调地址必须是有效的 http:\/\/ 或 https:\/\/ URL/)
    ).toBeInTheDocument();

    const publicUrlInput = screen.getByLabelText('公网 HTTPS 域名');
    const publicHintId = publicUrlInput.getAttribute('aria-describedby');
    expect(publicHintId).toBeTruthy();
    expect(
      document.getElementById(publicHintId!)?.querySelector('[role="status"], [role="alert"]')
    ).toBeNull();

    const oauthInput = screen.getByLabelText('默认 OAuth 回调地址');
    expect(oauthInput).toHaveAttribute('aria-invalid', 'true');
    const errorId = oauthInput.getAttribute('aria-errormessage');
    expect(errorId).toBeTruthy();
    const oauthErrorEl = document.getElementById(errorId!);
    expect(oauthErrorEl).toHaveTextContent(/OAuth 回调地址必须是有效的/);
    expect(oauthErrorEl?.querySelector('[role="status"], [role="alert"]')).toBeNull();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
