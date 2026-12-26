import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_UPDATE_CONFIG } from './systemSettingsTypes';
import { SystemUpdateSettingsForm } from './SystemUpdateSettingsForm';

describe('SystemUpdateSettingsForm', () => {
  it('patches update channel, switches, clamped check interval, and Watchtower fields', async () => {
    const user = userEvent.setup();
    const onPatchUpdate = vi.fn();

    render(
      <SystemUpdateSettingsForm
        updateCfg={{ ...DEFAULT_UPDATE_CONFIG, auto_check_enabled: true }}
        restarting={false}
        onPatchUpdate={onPatchUpdate}
      />
    );

    await user.selectOptions(screen.getByLabelText('更新通道'), 'dev');
    expect(onPatchUpdate).toHaveBeenCalledWith({ channel: 'dev' });

    fireEvent.change(screen.getByLabelText('检测周期（小时）'), { target: { value: '999' } });
    expect(onPatchUpdate).toHaveBeenCalledWith({ check_interval_hours: 168 });

    fireEvent.change(screen.getByLabelText('检测周期（小时）'), { target: { value: '' } });
    expect(onPatchUpdate).toHaveBeenCalledWith({ check_interval_hours: 6 });

    await user.click(screen.getByRole('switch', { name: '开启后台定时检测新版本' }));
    expect(onPatchUpdate).toHaveBeenCalledWith({ auto_check_enabled: false });

    await user.click(
      screen.getByRole('switch', {
        name: '发现新版本时通过已启用的通知渠道（Telegram / 企业微信等）提醒一次',
      })
    );
    expect(onPatchUpdate).toHaveBeenCalledWith({ notify_on_new_version: false });

    await user.click(
      screen.getByRole('switch', {
        name: '检测到同通道新版本后，在系统空闲时自动执行更新',
      })
    );
    expect(onPatchUpdate).toHaveBeenCalledWith({ auto_update_enabled: true });

    await user.click(screen.getByRole('button', { name: /展开可选 Watchtower HTTP API 配置/ }));
    fireEvent.change(screen.getByLabelText('Watchtower URL'), {
      target: { value: 'http://watchtower:8080/v1/update' },
    });
    expect(onPatchUpdate).toHaveBeenCalledWith({
      watchtower_url: 'http://watchtower:8080/v1/update',
    });

    fireEvent.change(screen.getByLabelText('Watchtower Token'), {
      target: { value: 'secret-tok' },
    });
    expect(onPatchUpdate).toHaveBeenCalledWith({
      watchtower_token: 'secret-tok',
      clear_watchtower_token: false,
    });
  });

  it('marks malformed Watchtower URL with aria-invalid and inline error alert', () => {
    render(
      <SystemUpdateSettingsForm
        updateCfg={{ ...DEFAULT_UPDATE_CONFIG, watchtower_url: 'ftp://invalid-host' }}
        restarting={false}
        onPatchUpdate={vi.fn()}
      />
    );

    const wtInput = screen.getByLabelText('Watchtower URL');
    expect(wtInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText(/Watchtower URL 必须是有效的/)).toBeInTheDocument();
  });

  it('disables update channel selector while applying an update', () => {
    render(
      <SystemUpdateSettingsForm
        updateCfg={{ ...DEFAULT_UPDATE_CONFIG }}
        restarting={false}
        applying={true}
        onPatchUpdate={vi.fn()}
      />
    );

    expect(screen.getByLabelText('更新通道')).toBeDisabled();
  });
});
