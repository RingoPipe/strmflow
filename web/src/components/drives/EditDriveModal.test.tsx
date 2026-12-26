import { useState } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AccountPool, GoogleAccount } from '../../types/accounts';
import { parseOpenListConfig, type DriveRecord } from '../../types/drives';
import { drivesApi } from '../../api/drives';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import type { DriveTreeController } from './useDriveTree';
import { EditDriveModal } from './EditDriveModal';

function makeEditState(drive: DriveRecord): NonNullable<DriveTreeController['editDrive']> {
  return {
    original: drive,
    provider_type: drive.provider_type === 'open_list' ? 'open_list' : 'google_drive',
    openlist_config: parseOpenListConfig(drive.provider_config_json),
    account_id: drive.account_id,
    watch_account_id: drive.watch_account_id || '',
    pool_id: drive.pool_id || '',
    pull_concurrency_mode: drive.pull_concurrency_mode === 'manual' ? 'manual' : 'auto',
    pull_concurrency: drive.pull_concurrency || 0,
    pull_stream_cap: drive.pull_stream_cap || 0,
    drive_name: drive.drive_name,
    remark: drive.remark,
  };
}

function EditDriveHarness({
  initialDrive = makeDrive(),
  accounts = [
    makeAccount({ id: 'acc-1', name: 'Main OAuth', read_only_lock: false }),
    makeAccount({
      id: 'acc-2',
      name: 'Watcher SA',
      auth_type: 'service_account',
      read_only_lock: true,
    }),
  ],
  pools = [makePool({ id: 'pool-1', name: 'SA Pool 1', account_ids: ['sa-1', 'sa-2'] })],
  initialSaving = false,
  onRefreshAll = vi.fn().mockResolvedValue(undefined),
  scheduleJobPoll = vi.fn(),
  notify = vi.fn(),
}: {
  initialDrive?: DriveRecord | null;
  accounts?: GoogleAccount[];
  pools?: AccountPool[];
  initialSaving?: boolean;
  onRefreshAll?: DriveTreeController['onRefreshAll'];
  scheduleJobPoll?: DriveTreeController['scheduleJobPoll'];
  notify?: DriveTreeController['notify'];
}) {
  const [editDrive, setEditDrive] = useState<DriveTreeController['editDrive']>(
    initialDrive ? makeEditState(initialDrive) : null
  );
  const [savingEdit, setSavingEdit] = useState(initialSaving);

  const ctrl = {
    accounts,
    pools,
    onRefreshAll,
    scheduleJobPoll,
    notify,
    editDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
  } as unknown as DriveTreeController;

  return <EditDriveModal ctrl={ctrl} />;
}

describe('EditDriveModal', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders nothing when editDrive is null', () => {
    render(<EditDriveHarness initialDrive={null} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('validates required drive_name, shows rename and push-account change warnings, and hides stream policy for personal drives', async () => {
    const user = userEvent.setup();
    const personalDrive = makeDrive({
      drive_id: 'root',
      drive_name: 'My Personal Drive',
      is_team_drive: false,
      watch_channel_id: 'ch-active',
      account_id: 'acc-1',
    });

    render(<EditDriveHarness initialDrive={personalDrive} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - My Personal Drive' });
    expect(within(dialog).getByText('个人盘')).toBeInTheDocument();
    expect(within(dialog).queryByText('目录树拉取流策略')).not.toBeInTheDocument();

    // Changing effective watch account while watch_channel_id is active shows warning
    expect(within(dialog).queryByText(/实际 Push 通知账号发生变更/)).not.toBeInTheDocument();
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /Webhook \/ 增量通知账号/ }),
      'acc-2'
    );
    expect(within(dialog).getByText(/实际 Push 通知账号发生变更/)).toBeInTheDocument();

    // Clearing drive_name disables submit button
    const nameInput = within(dialog).getByRole('textbox', { name: /网盘名称/ });
    const saveBtn = within(dialog).getByRole('button', { name: '保存修改' });
    await user.clear(nameInput);
    await user.type(nameInput, '   ');
    expect(saveBtn).toBeDisabled();

    // Typing a different name shows rename warning and re-enables save
    await user.clear(nameInput);
    await user.type(nameInput, 'New Personal Name');
    expect(within(dialog).getByText(/即将更改网盘根节点名/)).toBeInTheDocument();
    expect(saveBtn).toBeEnabled();
  });

  it('submits trimmed fields, clamps manual concurrency >= 1, and shows server notice as info toast', async () => {
    const user = userEvent.setup();
    const teamDrive = makeDrive({
      drive_id: 'drv-team',
      drive_name: 'Team Drive',
      is_team_drive: true,
      pull_concurrency_mode: 'manual',
      pull_concurrency: 0,
      remark: 'old',
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive').mockResolvedValue({
      drive: teamDrive,
      notice: '已停用旧 Push 通道',
    });
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    render(
      <EditDriveHarness initialDrive={teamDrive} onRefreshAll={onRefreshAll} notify={notify} />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Team Drive' });
    expect(within(dialog).getByText('共享盘')).toBeInTheDocument();
    expect(within(dialog).getByRole('group', { name: '目录树拉取流策略' })).toBeInTheDocument();

    const nameInput = within(dialog).getByRole('textbox', { name: /网盘名称/ });
    await user.clear(nameInput);
    await user.type(nameInput, '  Updated Team  ');

    const remarkInput = within(dialog).getByRole('textbox', { name: '备注说明' });
    await user.clear(remarkInput);
    await user.type(remarkInput, '  New note  ');

    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        'drv-team',
        expect.objectContaining({
          drive_name: 'Updated Team',
          remark: 'New note',
          pull_concurrency_mode: 'manual',
          pull_concurrency: 1,
        })
      );
    });
    expect(notify).toHaveBeenCalledWith('info', '已停用旧 Push 通道');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('supports continue-calibrate and recalibrate actions in StreamPolicyField', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({
      drive_id: 'drv-cal',
      drive_name: 'Calibrating Drive',
      is_team_drive: true,
      pull_concurrency_mode: 'auto',
      pull_concurrency: 8,
      pull_calibrated_at: null,
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive').mockResolvedValue({ drive });
    const pullSpy = vi
      .spyOn(drivesApi, 'pullTree')
      .mockResolvedValue({ started: true, message: '已启动探顶拉取' });
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const scheduleJobPoll = vi.fn();
    const notify = vi.fn();

    const { unmount } = render(
      <EditDriveHarness
        initialDrive={drive}
        onRefreshAll={onRefreshAll}
        scheduleJobPoll={scheduleJobPoll}
        notify={notify}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Calibrating Drive' });
    await user.click(within(dialog).getByRole('button', { name: '继续探顶' }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        'drv-cal',
        expect.objectContaining({ pull_concurrency_mode: 'auto', pull_concurrency: 8 })
      );
      expect(pullSpy).toHaveBeenCalledWith('drv-cal', { continueCalibrate: true });
    });
    expect(notify).toHaveBeenCalledWith('info', '已启动探顶拉取');
    expect(scheduleJobPoll).toHaveBeenCalledWith(200);
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Test recalibrate flow on a fresh mount
    unmount();
    updateSpy.mockClear();
    pullSpy.mockClear();
    scheduleJobPoll.mockClear();

    render(
      <EditDriveHarness
        initialDrive={drive}
        onRefreshAll={onRefreshAll}
        scheduleJobPoll={scheduleJobPoll}
        notify={notify}
      />
    );

    const dialog2 = screen.getByRole('dialog', { name: '编辑网盘 - Calibrating Drive' });
    await user.click(within(dialog2).getByRole('button', { name: '从头重校' }));

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        'drv-cal',
        expect.objectContaining({ pull_concurrency_mode: 'auto', pull_concurrency: 0 })
      );
      expect(pullSpy).toHaveBeenCalledWith('drv-cal', { recalibrate: true });
    });
    expect(scheduleJobPoll).toHaveBeenCalledWith(200);
  });

  it('surfaces updateDrive errors and blocks closing while savingEdit is true', async () => {
    const user = userEvent.setup();
    vi.spyOn(drivesApi, 'updateDrive').mockRejectedValue(new Error('保存失败'));
    const notify = vi.fn();

    const { unmount } = render(<EditDriveHarness notify={notify} />);
    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Media Team Drive' });
    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', '保存失败');
    });
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    unmount();
    render(<EditDriveHarness initialSaving />);
    const busyDialog = screen.getByRole('dialog', { name: '编辑网盘 - Media Team Drive' });
    expect(within(busyDialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(within(busyDialog).getByRole('button', { name: '保存中...' })).toBeDisabled();
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('shows inline role=alert error on blank drive_name and confirms dirty close inside ConfirmProvider', async () => {
    const user = userEvent.setup();
    render(
      <ConfirmProvider>
        <EditDriveHarness />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Media Team Drive' });
    const nameInput = within(dialog).getByRole('textbox', { name: /网盘名称/ });
    await user.clear(nameInput);

    expect(within(dialog).getByRole('alert')).toHaveTextContent('请填写网盘名称');
    expect(nameInput).toHaveAttribute('aria-invalid', 'true');

    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(screen.getByRole('dialog', { name: '编辑网盘 - Media Team Drive' })).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await user.click(await screen.findByRole('button', { name: '放弃修改' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('edits OpenList drives, validates host protocol, and saves OpenList config payload', async () => {
    const user = userEvent.setup();
    const olDrive = makeDrive({
      drive_id: 'ol-1',
      drive_name: 'OpenList 115',
      account_id: '',
      is_team_drive: false,
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({
        host: 'http://127.0.0.1:5244',
        token: '***',
        root_path: '/Media',
        password: '',
        qps_limit: 2,
        prune_unchanged_dirs: false,
        force_refresh: false,
      }),
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive').mockResolvedValue({ drive: olDrive });
    const notify = vi.fn();

    render(<EditDriveHarness initialDrive={olDrive} notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - OpenList 115' });
    const hostInput = within(dialog).getByRole('textbox', { name: /OpenList 服务地址/ });
    const saveBtn = within(dialog).getByRole('button', { name: '保存修改' });

    // Invalid host scheme shows inline error on save attempt
    await user.clear(hostInput);
    expect(saveBtn).toBeDisabled();
    await user.type(hostInput, 'ftp://invalid');
    expect(within(dialog).getByText(/http:\/\//)).toBeInTheDocument();
    await user.click(saveBtn);
    expect(updateSpy).not.toHaveBeenCalled();

    // Valid host clears error and saves OpenList payload
    await user.clear(hostInput);
    await user.type(hostInput, 'https://alist.home.lan');
    await user.click(saveBtn);

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        'ol-1',
        expect.objectContaining({
          drive_name: 'OpenList 115',
          provider_type: 'open_list',
          provider_config_json: expect.stringContaining('https://alist.home.lan'),
        })
      );
    });
    expect(notify).toHaveBeenCalledWith('success', '已保存网盘配置');
  });

  it('updates primary account and bound pool fields and surfaces calibration pull errors', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({
      drive_id: 'drv-team-2',
      drive_name: 'Team Pool Drive',
      is_team_drive: true,
      pull_concurrency_mode: 'auto',
      pull_concurrency: 6,
      pull_calibrated_at: null,
    });
    vi.spyOn(drivesApi, 'updateDrive').mockResolvedValue({ drive });
    vi.spyOn(drivesApi, 'pullTree').mockRejectedValue(new Error('探顶拉取启动失败'));
    const notify = vi.fn();

    render(<EditDriveHarness initialDrive={drive} notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Team Pool Drive' });
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /所属授权账号/ }),
      'acc-2'
    );
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /绑定并发读号池/ }),
      'pool-1'
    );

    await user.click(within(dialog).getByRole('button', { name: '继续探顶' }));
    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', '探顶拉取启动失败');
    });
  });

  it('supports Enter form submission, focuses first invalid field, and passes axe audit', async () => {
    const user = userEvent.setup();
    const olDrive = makeDrive({
      drive_id: 'ol-enter',
      drive_name: 'OpenList Enter',
      account_id: '',
      is_team_drive: false,
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({
        host: 'http://127.0.0.1:5244',
        token: '***',
        root_path: '/',
        password: '',
        qps_limit: 2,
        prune_unchanged_dirs: false,
        force_refresh: false,
      }),
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive').mockResolvedValue({ drive: olDrive });

    render(<EditDriveHarness initialDrive={olDrive} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - OpenList Enter' });
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    const hostInput = within(dialog).getByRole('textbox', { name: /OpenList 服务地址/ });
    await user.clear(hostInput);
    await user.type(hostInput, 'ftp://bad-host');

    const nameInput = within(dialog).getByRole('textbox', { name: /网盘名称/ });
    await user.click(nameInput);
    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));

    expect(updateSpy).not.toHaveBeenCalled();
    expect(hostInput).toHaveFocus();
    expect(hostInput).toHaveAttribute('aria-invalid', 'true');
  });

  it('blocks duplicate calibration pull clicks while saving is in flight', async () => {
    let resolveUpdate!: (value: { drive: DriveRecord }) => void;
    const drive = makeDrive({
      drive_id: 'drv-dup-cal',
      drive_name: 'Dup Cal Drive',
      is_team_drive: true,
      pull_concurrency_mode: 'auto',
      pull_concurrency: 4,
      pull_calibrated_at: null,
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveUpdate = resolve;
        })
    );
    const pullSpy = vi
      .spyOn(drivesApi, 'pullTree')
      .mockResolvedValue({ started: true, message: '已启动探顶拉取' });

    render(<EditDriveHarness initialDrive={drive} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Dup Cal Drive' });
    const calBtn = within(dialog).getByRole('button', { name: '继续探顶' });
    fireEvent.click(calBtn);
    fireEvent.click(calBtn);

    expect(updateSpy).toHaveBeenCalledTimes(1);

    resolveUpdate({ drive });
    await waitFor(() => {
      expect(pullSpy).toHaveBeenCalledTimes(1);
    });
  });

  it('validates edit form before triggering calibration pull', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({
      drive_id: 'drv-cal-invalid',
      drive_name: 'Valid Name',
      is_team_drive: true,
      pull_concurrency_mode: 'auto',
      pull_concurrency: 4,
      pull_calibrated_at: null,
    });
    const updateSpy = vi.spyOn(drivesApi, 'updateDrive');
    const pullSpy = vi.spyOn(drivesApi, 'pullTree');

    render(<EditDriveHarness initialDrive={drive} />);

    const dialog = screen.getByRole('dialog', { name: '编辑网盘 - Valid Name' });
    const nameInput = within(dialog).getByRole('textbox', { name: /网盘名称/ });
    await user.clear(nameInput);
    await user.click(within(dialog).getByRole('button', { name: '继续探顶' }));

    expect(updateSpy).not.toHaveBeenCalled();
    expect(pullSpy).not.toHaveBeenCalled();
    expect(nameInput).toHaveFocus();
    expect(within(dialog).getByRole('alert')).toHaveTextContent('请填写网盘名称');
  });
});
