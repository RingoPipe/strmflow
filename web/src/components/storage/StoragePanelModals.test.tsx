import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { StoragePanelController } from './storagePanelTabs';
import {
  createDefaultAlistTarget,
  createDefaultMountCheck,
  createDefaultRcloneTarget,
} from './storageHelpers';
import { StoragePanelModals } from './StoragePanelModals';

function makeController(overrides: Partial<StoragePanelController> = {}): StoragePanelController {
  return {
    tab: 'rclone',
    setTab: vi.fn(),
    editRc: null,
    setEditRc: vi.fn(),
    editRcDirty: false,
    savingRc: false,
    testingRclone: false,
    testingRcloneId: null,
    rcFieldErrors: {},
    saveRcloneItem: vi.fn(async () => true),
    openAddRclone: vi.fn(),
    openEditRclone: vi.fn(),
    closeRcloneModal: vi.fn(),
    toggleRclone: vi.fn(async () => {}),
    testRclone: vi.fn(async () => {}),
    deleteRclone: vi.fn(async () => {}),
    refreshingRclone: false,
    refreshAllRclone: vi.fn(async () => {}),
    editAl: null,
    setEditAl: vi.fn(),
    editAlDirty: false,
    savingAl: false,
    testingAlist: false,
    testingAlistId: null,
    alFieldErrors: {},
    saveAlistItem: vi.fn(async () => true),
    openAddAlist: vi.fn(),
    openEditAlist: vi.fn(),
    closeAlistModal: vi.fn(),
    toggleAlist: vi.fn(async () => {}),
    testAlist: vi.fn(async () => {}),
    deleteAlist: vi.fn(async () => {}),
    editMount: null,
    setEditMount: vi.fn(),
    editMountDirty: false,
    savingMount: false,
    testingMountId: null,
    mountFieldErrors: {},
    saveMountItem: vi.fn(async () => true),
    openAddMount: vi.fn(),
    openEditMount: vi.fn(),
    toggleMount: vi.fn(async () => {}),
    testMount: vi.fn(async () => {}),
    deleteMount: vi.fn(async () => {}),
    sharedRegex: [],
    setSharedRegex: vi.fn(),
    isDirty: false,
    reset: vi.fn(),
    saving: false,
    saveSharedRegex: vi.fn(async () => {}),
    ...overrides,
  };
}

describe('StoragePanelModals', () => {
  it('renders no dialogs when all editing states are null', () => {
    render(<StoragePanelModals sharedRegexMappings={[]} ctrl={makeController()} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('wires Rclone, Alist, and MountCheck modal close, test, and save callbacks', async () => {
    const user = userEvent.setup();
    const rclone = createDefaultRcloneTarget(1);
    const alist = createDefaultAlistTarget(2);
    const mount = createDefaultMountCheck(3);

    const rcCtrl = makeController({ editRc: { idx: -1, item: rclone } });
    const { rerender } = render(<StoragePanelModals sharedRegexMappings={[]} ctrl={rcCtrl} />);

    const rcDialog = await screen.findByRole('dialog', { name: '添加 Rclone 实例' });
    await user.click(within(rcDialog).getByRole('button', { name: '测试连接' }));
    expect(rcCtrl.testRclone).toHaveBeenCalledWith(rclone);
    await user.click(within(rcDialog).getByRole('button', { name: '保存' }));
    expect(rcCtrl.saveRcloneItem).toHaveBeenCalledTimes(1);
    await user.click(within(rcDialog).getByRole('button', { name: '取消' }));
    expect(rcCtrl.closeRcloneModal).toHaveBeenCalledTimes(1);

    const alCtrl = makeController({ editAl: { idx: -1, item: alist } });
    rerender(<StoragePanelModals sharedRegexMappings={[]} ctrl={alCtrl} />);

    const alDialog = await screen.findByRole('dialog', { name: '添加 Alist 实例' });
    await user.click(within(alDialog).getByRole('button', { name: '测试连接' }));
    expect(alCtrl.testAlist).toHaveBeenCalledWith(alist);
    await user.click(within(alDialog).getByRole('button', { name: '保存' }));
    expect(alCtrl.saveAlistItem).toHaveBeenCalledTimes(1);
    await user.click(within(alDialog).getByRole('button', { name: '取消' }));
    expect(alCtrl.closeAlistModal).toHaveBeenCalledTimes(1);

    const mountCtrl = makeController({ editMount: { idx: -1, item: mount } });
    rerender(<StoragePanelModals sharedRegexMappings={[]} ctrl={mountCtrl} />);

    const mountDialog = await screen.findByRole('dialog', { name: '添加掉盘检测组' });
    await user.click(within(mountDialog).getByRole('button', { name: '保存' }));
    expect(mountCtrl.saveMountItem).toHaveBeenCalledTimes(1);
    await user.click(within(mountDialog).getByRole('button', { name: '取消' }));
    expect(mountCtrl.setEditMount).toHaveBeenCalledWith(null);
  });
});
