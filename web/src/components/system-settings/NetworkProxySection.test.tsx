import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AppConfig } from '../../types/config';
import { makeConfig } from '../../test/fixtures';
import { NetworkProxySection } from './NetworkProxySection';

describe('NetworkProxySection', () => {
  it('updates proxy, QPS, delay, personal drive alias, and toggles strict SSRF allowlist', async () => {
    const user = userEvent.setup();
    const onAllowlistSpy = vi.fn();
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      const [allowlistText, setAllowlistText] = useState('');
      latest = draft;
      return (
        <NetworkProxySection
          draft={draft}
          allowlistText={allowlistText}
          onAllowlistTextChange={(raw) => {
            setAllowlistText(raw);
            onAllowlistSpy(raw);
          }}
          onChange={setDraft}
        />
      );
    }

    const { container } = render(<Harness />);

    expect(screen.queryByLabelText('出站内网白名单')).not.toBeInTheDocument();

    await user.type(screen.getByLabelText('代理服务器'), 'socks5h://127.0.0.1:7891');

    const qpsInput = screen.getByLabelText('Google API 速率 (QPS)');
    await user.clear(qpsInput);
    expect(latest.google.qps_limit).toBe(4); // fallback when cleared

    const delayInput = screen.getByLabelText('分页请求延迟 (ms)');
    await user.clear(delayInput);
    await user.type(delayInput, '150');

    const aliasInput = screen.getByLabelText('个人云端硬盘名称');
    await user.clear(aliasInput);
    await user.type(aliasInput, 'Personal GD');

    // Toggle strict outbound SSRF switch
    await user.click(screen.getByRole('switch', { name: /开启严格模式/ }));
    const allowlistArea = screen.getByLabelText('出站内网白名单');
    await user.type(allowlistArea, '127.0.0.1');

    expect(latest.google).toMatchObject({
      proxy_url: 'socks5h://127.0.0.1:7891',
      qps_limit: 4,
      list_delay_ms: 150,
      personal_drive_alias: 'Personal GD',
    });
    expect(latest.server.block_private_outbound).toBe(true);
    expect(onAllowlistSpy).toHaveBeenLastCalledWith('127.0.0.1');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('defaults undefined list_delay_ms to 250', () => {
    const draft = makeConfig({
      google: { ...makeConfig().google, list_delay_ms: undefined as unknown as number },
    });

    render(
      <NetworkProxySection
        draft={draft}
        allowlistText=""
        onAllowlistTextChange={vi.fn()}
        onChange={vi.fn()}
      />
    );

    expect(screen.getByLabelText('分页请求延迟 (ms)')).toHaveValue(250);
  });

  it('warns on invalid proxy URL and overly broad SSRF allowlist entries', async () => {
    const draft = makeConfig({
      google: {
        ...makeConfig().google,
        proxy_url: 'ftp://127.0.0.1:7890',
      },
      server: {
        ...makeConfig().server,
        block_private_outbound: true,
        outbound_allowlist: ['127.0.0.1', '0.0.0.0/0', '*'],
      },
    });

    const { container } = render(
      <NetworkProxySection
        draft={draft}
        allowlistText={'127.0.0.1\n0.0.0.0/0\n*'}
        onAllowlistTextChange={vi.fn()}
        onChange={vi.fn()}
      />
    );

    expect(screen.getByText(/代理地址格式无效/)).toBeInTheDocument();
    expect(screen.getByText(/检测到宽泛白名单条目（0\.0\.0\.0\/0、\*）/)).toBeInTheDocument();

    const proxyInput = screen.getByLabelText('代理服务器');
    expect(proxyInput).toHaveAttribute('aria-invalid', 'true');
    const errorId = proxyInput.getAttribute('aria-errormessage');
    expect(errorId).toBeTruthy();
    const proxyErrorEl = document.getElementById(errorId!);
    expect(proxyErrorEl).toHaveTextContent(/代理地址格式无效/);
    expect(proxyErrorEl?.querySelector('[role="status"], [role="alert"]')).toBeNull();

    const allowlistArea = screen.getByLabelText('出站内网白名单');
    const describedByIds = (allowlistArea.getAttribute('aria-describedby') || '')
      .split(/\s+/)
      .filter(Boolean);
    expect(describedByIds.length).toBeGreaterThan(0);
    const allowlistWarnEl = describedByIds
      .map((id) => document.getElementById(id))
      .find((el) => el?.getAttribute('role') === 'status');
    expect(allowlistWarnEl).toBeTruthy();
    expect(allowlistWarnEl?.querySelector('[role="status"], [role="alert"]')).toBeNull();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
