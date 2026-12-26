import { useState } from 'react';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { AppConfig } from '../../types/config';
import { installFetchRouter, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { LoggingPolicySection } from './LoggingPolicySection';
import { getToasts } from '../../stores/toastStore';

describe('LoggingPolicySection', () => {
  it('updates logging fields with numeric fallbacks and guards log file cleanup with confirmation', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/logs/clear-files': () => ({ removed_files: 4 }),
    });
    let latest: AppConfig = makeConfig();

    function Harness() {
      const [draft, setDraft] = useState<AppConfig>(latest);
      latest = draft;
      return (
        <ConfirmProvider>
          <LoggingPolicySection draft={draft} onChange={setDraft} />
        </ConfirmProvider>
      );
    }

    const { container } = render(<Harness />);

    await user.selectOptions(screen.getByLabelText('日志级别'), 'debug');

    const switches = screen.getAllByRole('switch');
    // 0: 写入磁盘日志, 1: 过期日志清理
    await user.click(switches[0]);
    await user.click(switches[1]);

    const logDir = screen.getByLabelText('日志存储目录');
    await user.clear(logDir);
    await user.type(logDir, '/var/log/strmflow');

    const maxSize = screen.getByLabelText('单文件上限 (MB)');
    await user.clear(maxSize);
    expect(latest.logging.log_max_size_mb).toBe(10); // fallback when cleared
    await user.clear(maxSize);
    await user.type(maxSize, '25');

    const retention = screen.getByLabelText('保留天数');
    await user.clear(retention);
    expect(latest.logging.retention_days).toBe(7); // fallback when cleared
    await user.clear(retention);
    await user.type(retention, '14');

    const cronInput = screen.getByLabelText('清理 Cron');
    await user.clear(cronInput);
    await user.type(cronInput, '0 3 * * *');

    expect(latest.logging).toEqual({
      log_level: 'debug',
      log_save_enabled: true,
      log_dir: '/var/log/strmflow',
      log_max_size_mb: 1025,
      cleanup_enabled: true,
      retention_days: 714,
      cleanup_cron: '0 3 * * *',
    });

    // Cancel cleanup -> no API call
    await user.click(screen.getByRole('button', { name: /立即清理日志文件/ }));
    const cancelDialog = await screen.findByRole('dialog');
    await user.click(within(cancelDialog).getByRole('button', { name: '取消' }));
    expect(calls).toHaveLength(0);

    // Confirm cleanup -> calls clear-files endpoint and notifies
    await user.click(screen.getByRole('button', { name: /立即清理日志文件/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已删除 4 个日志文件' })
    );

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('notifies error toast when clearing log files fails', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/logs/clear-files': () =>
        new Response(JSON.stringify({ error: '权限不足' }), {
          status: 500,
          headers: { 'Content-Type': 'application/json' },
        }),
    });

    render(
      <ConfirmProvider>
        <LoggingPolicySection draft={makeConfig()} onChange={() => {}} />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /立即清理日志文件/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.stringContaining('权限不足') })
      );
    });
  });

  it('disables cleanup button with aria-busy while clear-files request is pending', async () => {
    const user = userEvent.setup();
    let resolveClear!: (resp: Response) => void;
    installFetchRouter({
      'POST /api/logs/clear-files': () =>
        new Promise<Response>((resolve) => {
          resolveClear = resolve;
        }),
    });

    render(
      <ConfirmProvider>
        <LoggingPolicySection draft={makeConfig()} onChange={() => {}} />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /立即清理日志文件/ }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    const busyBtn = await screen.findByRole('button', { name: /清理中/ });
    expect(busyBtn).toBeDisabled();
    expect(busyBtn).toHaveAttribute('aria-busy', 'true');

    resolveClear(
      new Response(JSON.stringify({ removed_files: 2 }), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      })
    );

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /立即清理日志文件/ })).toBeEnabled();
    });
    expect(screen.getByRole('status')).toHaveTextContent('已删除 2 个日志文件');
  });

  it('marks invalid log directory and cron expression with aria-invalid and inline alerts', () => {
    const invalidDraft = makeConfig({
      logging: {
        ...makeConfig().logging,
        log_save_enabled: true,
        log_dir: '   ',
        cleanup_enabled: true,
        cleanup_cron: 'bad-cron',
      },
    });

    render(
      <ConfirmProvider>
        <LoggingPolicySection draft={invalidDraft} onChange={() => {}} />
      </ConfirmProvider>
    );

    expect(screen.getByLabelText('日志存储目录')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('清理 Cron')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText(/清理 Cron 表达式格式无效/)).toBeInTheDocument();
  });

  it('allows zero log_max_size_mb and retention_days when disabled and flags values above backend caps', () => {
    const disabledZeroDraft = makeConfig({
      logging: {
        ...makeConfig().logging,
        log_save_enabled: false,
        log_max_size_mb: 0,
        cleanup_enabled: false,
        retention_days: 0,
      },
    });

    const { rerender } = render(
      <ConfirmProvider>
        <LoggingPolicySection draft={disabledZeroDraft} onChange={() => {}} />
      </ConfirmProvider>
    );

    expect(screen.getByLabelText('单文件上限 (MB)')).not.toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('保留天数')).not.toHaveAttribute('aria-invalid', 'true');

    const overCapDraft = makeConfig({
      logging: {
        ...makeConfig().logging,
        log_save_enabled: false,
        log_max_size_mb: 10241,
        cleanup_enabled: false,
        retention_days: 3651,
      },
    });
    rerender(
      <ConfirmProvider>
        <LoggingPolicySection draft={overCapDraft} onChange={() => {}} />
      </ConfirmProvider>
    );

    expect(screen.getByLabelText('单文件上限 (MB)')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText('保留天数')).toHaveAttribute('aria-invalid', 'true');
  });
});
