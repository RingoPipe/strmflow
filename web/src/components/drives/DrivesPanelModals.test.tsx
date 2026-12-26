import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeDrive } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import {
  createDefaultImportForm,
  createDefaultNewDrive,
  createEditDriveState,
} from './drive-tree/driveTreeForms';
import { DEFAULT_DEDUPE_OPTS } from './driveHelpers';
import { DrivesPanelModals } from './DrivesPanelModals';
import type { DriveTreeController } from './useDriveTree';

function makeController(overrides: Partial<DriveTreeController> = {}): DriveTreeController {
  const drive = makeDrive();
  return {
    drives: [drive],
    accounts: [makeAccount()],
    pools: [],
    accountDriveRoles: [],
    activeJobs: [],
    jobsFetchedAt: Date.now(),
    onRefreshAll: vi.fn(async () => {}),
    scheduleJobPoll: vi.fn(),
    notify: vi.fn(),
    showAddModal: false,
    setShowAddModal: vi.fn(),
    closeAddDriveModal: vi.fn(),
    newDrive: createDefaultNewDrive('acc-1'),
    setNewDrive: vi.fn(),
    showImportModal: false,
    setShowImportModal: vi.fn(),
    closeImportBenchDbModal: vi.fn(),
    importForm: createDefaultImportForm('acc-1'),
    setImportForm: vi.fn(),
    editDrive: null,
    setEditDrive: vi.fn(),
    savingEdit: false,
    setSavingEdit: vi.fn(),
    openEditDriveModal: vi.fn(),
    dupDriveId: drive.drive_id,
    showDedupeModal: false,
    setShowDedupeModal: vi.fn(),
    dedupeOpts: DEFAULT_DEDUPE_OPTS,
    setDedupeOpts: vi.fn(),
    runningDedupe: false,
    dedupeReport: null,
    setDedupeReport: vi.fn(),
    controlDriveJob: vi.fn(async () => {}),
    runDedupeAction: vi.fn(async () => {}),
    ...overrides,
  } as unknown as DriveTreeController;
}

describe('DrivesPanelModals', () => {
  it('renders and closes editDrive modal and guards closing while savingEdit is true', async () => {
    const user = userEvent.setup();
    const setEditDrive = vi.fn();
    const editDrive = createEditDriveState(makeDrive());

    const { rerender } = render(
      <ConfirmProvider>
        <DrivesPanelModals ctrl={makeController({ editDrive, savingEdit: true, setEditDrive })} />
      </ConfirmProvider>
    );

    const dialog = await screen.findByRole('dialog', { name: '编辑网盘 - Media Team Drive' });
    expect(dialog).toBeInTheDocument();
    // Move focus off the auto-focused info tooltip trigger when savingEdit disables the close
    // button so Escape targets the modal itself rather than dismissing an open tooltip layer.
    await user.click(dialog);
    await user.keyboard('{Escape}');
    expect(setEditDrive).not.toHaveBeenCalled();

    rerender(
      <ConfirmProvider>
        <DrivesPanelModals ctrl={makeController({ editDrive, savingEdit: false, setEditDrive })} />
      </ConfirmProvider>
    );

    await user.click(dialog);
    await user.keyboard('{Escape}');
    expect(setEditDrive).toHaveBeenCalledWith(null);
  });

  it('renders and closes DriveDedupeModal via setShowDedupeModal', async () => {
    const user = userEvent.setup();
    const setShowDedupeModal = vi.fn();

    render(
      <ConfirmProvider>
        <DrivesPanelModals ctrl={makeController({ showDedupeModal: true, setShowDedupeModal })} />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('dialog', {
        name: /一键整合（合并同名目录 \/ 去重 \/ 清理空项）/,
      })
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '关闭' }));
    expect(setShowDedupeModal).toHaveBeenCalledWith(false);
  });
});
