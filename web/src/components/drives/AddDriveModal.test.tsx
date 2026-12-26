import { useState } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import { drivesApi } from '../../api/drives';
import { makeAccount, makeDrive } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { createDefaultNewDrive, type DriveTreeController } from './useDriveTree';
import { AddDriveModal } from './AddDriveModal';

function AddDriveHarness({
  initialOpen = true,
  accounts = [
    makeAccount({ id: 'acc-oauth', name: 'Main OAuth', auth_type: 'oauth' }),
    makeAccount({ id: 'acc-sa', name: 'Service Acc', auth_type: 'service_account' }),
  ],
  onRefreshAll = vi.fn().mockResolvedValue(undefined),
  notify = vi.fn(),
}: {
  initialOpen?: boolean;
  accounts?: GoogleAccount[];
  onRefreshAll?: DriveTreeController['onRefreshAll'];
  notify?: DriveTreeController['notify'];
}) {
  const [showAddModal, setShowAddModal] = useState(initialOpen);
  const [newDrive, setNewDrive] = useState(() => createDefaultNewDrive(accounts[0]?.id || ''));

  const ctrl = {
    accounts,
    onRefreshAll,
    notify,
    showAddModal,
    setShowAddModal,
    newDrive,
    setNewDrive,
  } as unknown as DriveTreeController;

  return <AddDriveModal ctrl={ctrl} />;
}

describe('AddDriveModal', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders nothing when showAddModal is false', () => {
    render(<AddDriveHarness initialOpen={false} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('renders accessible dialog, formats account labels, and auto-toggles team drive when Drive ID is root', async () => {
    const user = userEvent.setup();
    render(<AddDriveHarness />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    expect(dialog).toBeInTheDocument();

    const accountSelect = within(dialog).getByLabelText(/授权账号/);
    expect(accountSelect).toHaveTextContent('[OAuth] Main OAuth');
    expect(accountSelect).toHaveTextContent('[SA · 永不过期] Service Acc');

    const teamSwitch = within(dialog).getByRole('switch');
    expect(teamSwitch).toHaveAttribute('aria-checked', 'true');

    const driveIdInput = within(dialog).getByRole('textbox', { name: /Drive ID/ });
    await user.type(driveIdInput, ' root ');
    expect(teamSwitch).toHaveAttribute('aria-checked', 'false');

    await user.clear(driveIdInput);
    await user.type(driveIdInput, '0ATeamDriveId');
    expect(teamSwitch).toHaveAttribute('aria-checked', 'true');

    // Manual switch toggle works independently
    await user.click(teamSwitch);
    expect(teamSwitch).toHaveAttribute('aria-checked', 'false');
  });

  it('submits drive payload, closes modal, notifies success, and refreshes data', async () => {
    const user = userEvent.setup();
    const saveSpy = vi.spyOn(drivesApi, 'saveDrive').mockResolvedValue(makeDrive());
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    render(<AddDriveHarness onRefreshAll={onRefreshAll} notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.selectOptions(within(dialog).getByRole('combobox', { name: /授权账号/ }), 'acc-sa');
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /Webhook \/ 增量通知账号/ }),
      'acc-oauth'
    );
    await user.type(within(dialog).getByRole('textbox', { name: /Drive ID/ }), '0ADrive123');
    await user.type(within(dialog).getByRole('textbox', { name: /显示名称/ }), '4K Cinema');
    await user.type(within(dialog).getByRole('textbox', { name: '备注' }), 'Primary archive');
    await user.click(within(dialog).getByRole('button', { name: '确定' }));

    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith({
        account_id: 'acc-sa',
        watch_account_id: 'acc-oauth',
        drive_id: '0ADrive123',
        drive_name: '4K Cinema',
        remark: 'Primary archive',
        is_team_drive: true,
      });
    });
    expect(notify).toHaveBeenCalledWith('success', '已添加网盘');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('validates required fields inline, moves focus to first invalid control, and prunes errors on edit', async () => {
    const user = userEvent.setup();
    const saveSpy = vi.spyOn(drivesApi, 'saveDrive').mockResolvedValue(makeDrive());

    render(<AddDriveHarness />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    const accountSelect = within(dialog).getByRole('combobox', { name: /授权账号/ });
    await user.selectOptions(accountSelect, '');
    await user.click(within(dialog).getByRole('button', { name: '确定' }));

    expect(saveSpy).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: '手动添加网盘' })).toBeInTheDocument();

    const driveIdInput = within(dialog).getByRole('textbox', { name: /Drive ID/ });
    const nameInput = within(dialog).getByRole('textbox', { name: /显示名称/ });

    expect(accountSelect).toHaveAttribute('aria-invalid', 'true');
    expect(driveIdInput).toHaveAttribute('aria-invalid', 'true');
    expect(nameInput).toHaveAttribute('aria-invalid', 'true');
    expect(document.activeElement).toBe(accountSelect);

    const alerts = within(dialog).getAllByRole('alert');
    expect(alerts.map((el) => el.textContent)).toEqual(
      expect.arrayContaining(['请选择授权账号', '请填写 Drive ID', '请填写显示名称'])
    );

    await user.selectOptions(accountSelect, 'acc-oauth');
    expect(accountSelect).not.toHaveAttribute('aria-invalid', 'true');
    expect(within(dialog).queryByText('请选择授权账号')).not.toBeInTheDocument();
  });

  it('keeps modal open and shows error banner when saveDrive fails', async () => {
    const user = userEvent.setup();
    vi.spyOn(drivesApi, 'saveDrive').mockRejectedValue(new Error('Drive ID 已存在'));
    const notify = vi.fn();

    render(<AddDriveHarness notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /授权账号/ }),
      'acc-oauth'
    );
    await user.type(within(dialog).getByRole('textbox', { name: /Drive ID/ }), '0ADrive123');
    await user.type(within(dialog).getByRole('textbox', { name: /显示名称/ }), '4K Cinema');
    await user.click(within(dialog).getByRole('button', { name: '确定' }));

    await waitFor(() => {
      expect(within(dialog).getByRole('alert')).toHaveTextContent('Drive ID 已存在');
    });
    expect(screen.getByRole('dialog', { name: '手动添加网盘' })).toBeInTheDocument();
  });

  it('closes modal via cancel button and Escape key', async () => {
    const user = userEvent.setup();
    const { unmount } = render(<AddDriveHarness />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    unmount();
    render(<AddDriveHarness />);
    expect(screen.getByRole('dialog', { name: '手动添加网盘' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('confirms before discarding dirty edits and resets fields after confirmed close', async () => {
    const user = userEvent.setup();
    render(
      <ConfirmProvider>
        <AddDriveHarness />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.type(within(dialog).getByRole('textbox', { name: /Drive ID/ }), '0ADirtyDrive');

    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(screen.getByRole('dialog', { name: '手动添加网盘' })).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '放弃修改' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('prevents duplicate submissions and blocks close while saveDrive is in flight', async () => {
    const user = userEvent.setup();
    let resolveSave!: (value: DriveRecord) => void;
    const saveSpy = vi.spyOn(drivesApi, 'saveDrive').mockImplementation(
      () =>
        new Promise<DriveRecord>((resolve) => {
          resolveSave = resolve;
        })
    );

    render(
      <ConfirmProvider>
        <AddDriveHarness />
      </ConfirmProvider>
    );

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.selectOptions(
      within(dialog).getByRole('combobox', { name: /授权账号/ }),
      'acc-oauth'
    );
    await user.type(within(dialog).getByRole('textbox', { name: /Drive ID/ }), '0ASubmitOnce');
    await user.type(within(dialog).getByRole('textbox', { name: /显示名称/ }), 'Submit Once');
    const submitBtn = within(dialog).getByRole('button', { name: '确定' });

    fireEvent.click(submitBtn);
    fireEvent.click(submitBtn);

    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(within(dialog).getByRole('button', { name: '提交中...' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '关闭弹窗' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog', { name: '手动添加网盘' })).toBeInTheDocument();

    resolveSave(makeDrive());
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });
  });

  it('switches to OpenList provider, validates host/name inline, and submits OpenList payload', async () => {
    const user = userEvent.setup();
    const saveSpy = vi.spyOn(drivesApi, 'saveDrive').mockResolvedValue(makeDrive());
    const onRefreshAll = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    render(<AddDriveHarness accounts={[]} onRefreshAll={onRefreshAll} notify={notify} />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    const providerSelect = within(dialog).getByRole('combobox', { name: /网盘来源/ });
    await user.selectOptions(providerSelect, 'open_list');

    // Empty OpenList submit triggers inline errors for host and display name
    await user.click(within(dialog).getByRole('button', { name: '确定' }));
    expect(saveSpy).not.toHaveBeenCalled();
    expect(within(dialog).getByText('请填写 OpenList 服务地址')).toBeInTheDocument();
    expect(within(dialog).getByText('请填写显示名称')).toBeInTheDocument();

    const hostInput = within(dialog).getByRole('textbox', { name: /OpenList 服务地址/ });
    await user.type(hostInput, 'https://alist.example.com');
    await user.type(within(dialog).getByRole('textbox', { name: /显示名称/ }), '  OpenList 115  ');
    await user.type(
      within(dialog).getByRole('textbox', { name: /自定义 Drive ID/ }),
      '  ol-custom  '
    );
    await user.type(within(dialog).getByRole('textbox', { name: '备注' }), '  remote alist  ');

    // Switching back to google_drive and back to open_list preserves OpenList config
    await user.selectOptions(providerSelect, 'google_drive');
    expect(within(dialog).getByRole('combobox', { name: /授权账号/ })).toBeInTheDocument();
    await user.selectOptions(providerSelect, 'open_list');

    await user.click(within(dialog).getByRole('button', { name: '确定' }));

    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          drive_id: 'ol-custom',
          account_id: '',
          watch_account_id: '',
          drive_name: 'OpenList 115',
          remark: 'remote alist',
          is_team_drive: false,
          provider_type: 'open_list',
          provider_config_json: expect.stringContaining('https://alist.example.com'),
        })
      );
    });
    expect(notify).toHaveBeenCalledWith('success', '已添加网盘');
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('clears stale validation errors when switching provider_type', async () => {
    const user = userEvent.setup();
    render(<AddDriveHarness accounts={[]} />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    await user.click(within(dialog).getByRole('button', { name: '确定' }));
    expect(within(dialog).getByText('请选择授权账号')).toBeInTheDocument();
    expect(within(dialog).getByText('请填写 Drive ID')).toBeInTheDocument();

    const providerSelect = within(dialog).getByRole('combobox', { name: /网盘来源/ });
    await user.selectOptions(providerSelect, 'open_list');

    expect(within(dialog).queryByRole('alert')).not.toBeInTheDocument();
    expect(within(dialog).getByRole('textbox', { name: /OpenList 服务地址/ })).not.toHaveAttribute(
      'aria-invalid',
      'true'
    );
  });

  it('rejects Drive IDs containing internal spaces or slashes and supports Enter-key submission', async () => {
    const user = userEvent.setup();
    const saveSpy = vi.spyOn(drivesApi, 'saveDrive').mockResolvedValue(makeDrive());

    render(<AddDriveHarness />);

    const dialog = screen.getByRole('dialog', { name: '手动添加网盘' });
    const driveIdInput = within(dialog).getByRole('textbox', { name: /Drive ID/ });
    const nameInput = within(dialog).getByRole('textbox', { name: /显示名称/ });

    await user.type(driveIdInput, '0A bad/id');
    await user.type(nameInput, 'Bad Drive{Enter}');

    expect(saveSpy).not.toHaveBeenCalled();
    expect(within(dialog).getByText('Drive ID 不能包含空格或斜杠')).toBeInTheDocument();
    expect(driveIdInput).toHaveAttribute('aria-invalid', 'true');

    await user.clear(driveIdInput);
    await user.type(driveIdInput, '0AValidDrive');
    await user.click(nameInput);
    await user.keyboard('{Enter}');

    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          drive_id: '0AValidDrive',
          drive_name: 'Bad Drive',
        })
      );
    });
  });
});
