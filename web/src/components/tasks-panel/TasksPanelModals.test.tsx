import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { drivesApi } from '../../api/drives';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../../test/fixtures';
import type { SyncExecutionStats } from '../../types/tasks';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import type { useTaskEditor } from '../tasks/useTaskEditor';
import { TasksPanelModals } from './TasksPanelModals';

function makeSyncExecutionStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Report Task',
    mode: 'full_tree',
    dry_run: false,
    strm_created: 0,
    strm_updated: 0,
    strm_deleted: 0,
    folders_fast_deleted: 0,
    meta_downloaded: 0,
    meta_uploaded: 0,
    meta_deleted_or_gc: 0,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    duration_ms: 100,
    sample_actions: [],
    errors: [],
    ...overrides,
  };
}

type EditorHandle = ReturnType<typeof useTaskEditor>;

function makeEditorMock(overrides: Partial<EditorHandle> = {}): EditorHandle {
  return {
    editing: null,
    setEditing: vi.fn(),
    isDirty: false,
    saving: false,
    fieldErrors: {},
    editTab: 'dirs',
    setEditTab: vi.fn(),
    pickerDriveId: null,
    setPickerDriveId: vi.fn(),
    pickerDrive: undefined,
    kw: '',
    setKw: vi.fn(),
    statusFilter: 'all',
    setStatusFilter: vi.fn(),
    driveFilter: '',
    setDriveFilter: vi.fn(),
    filtered: [],
    runningTaskId: '',
    runningLabel: '',
    report: null,
    setReport: vi.fn(),
    taskForReport: null,
    setMappingsOnEditing: vi.fn(),
    openCreateTask: vi.fn(),
    openEditTask: vi.fn(),
    openCloneTask: vi.fn(),
    confirmPickedDirs: vi.fn(),
    saveEditing: vi.fn(),
    triggerJobPoll: vi.fn(),
    runTask: vi.fn(),
    ...overrides,
  };
}

describe('TasksPanelModals', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('opens and closes TaskReportModal via editor.setReport(null)', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-1', name: 'Report Task' });
    const editor = makeEditorMock({
      report: makeSyncExecutionStats({ task_id: 'task-1', strm_created: 3 }),
      taskForReport: task,
    });

    render(
      <ConfirmProvider>
        <TasksPanelModals
          editor={editor}
          drives={[makeDrive()]}
          pools={[makePool()]}
          accounts={[makeAccount()]}
          config={makeConfig()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    expect(await screen.findByText(/运行结果 - Report Task/)).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(editor.setReport).toHaveBeenCalledWith(null);
  });

  it('wires TaskConfiguratorModal openDirPicker and close callbacks for edit drafts', async () => {
    const user = userEvent.setup();
    const task = makeTask({ id: 'task-edit', name: 'Editable Task', drive_id: 'drv-1' });
    const editor = makeEditorMock({
      editing: task,
      saving: false,
    });

    render(
      <ConfirmProvider>
        <TasksPanelModals
          editor={editor}
          drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Primary Drive' })]}
          pools={[makePool()]}
          accounts={[makeAccount()]}
          config={makeConfig()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    const browseBtn = await screen.findByRole('button', { name: /从网盘目录树勾选文件夹/ });
    await user.click(browseBtn);
    expect(editor.setPickerDriveId).toHaveBeenCalledWith('drv-1');

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(editor.setEditing).toHaveBeenCalledWith(null);
  });

  it('falls back to pickerDriveId when pickerDrive is missing and resets pickerDriveId on close', async () => {
    const user = userEvent.setup();
    const browseSpy = vi.spyOn(drivesApi, 'browseTree').mockResolvedValue({
      parent_id: 'drv-orphan',
      current_path: '/',
      items: [],
    });
    const editor = makeEditorMock({
      editing: makeTask({ id: '', name: 'New Task', drive_id: 'drv-orphan' }),
      pickerDriveId: 'drv-orphan',
      pickerDrive: undefined,
    });

    render(
      <ConfirmProvider>
        <TasksPanelModals
          editor={editor}
          drives={[]}
          pools={[]}
          accounts={[]}
          config={makeConfig()}
          onOpenDriveDuplicates={vi.fn()}
        />
      </ConfirmProvider>
    );

    const pickerDialog = await screen.findByRole('dialog', {
      name: /选择网盘监控文件夹/,
    });
    expect(pickerDialog).toBeInTheDocument();
    expect(browseSpy).toHaveBeenCalledWith(
      'drv-orphan',
      'drv-orphan',
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(screen.getByRole('button', { name: 'drv-orphan' })).toBeInTheDocument();

    const cancelButtons = screen.getAllByRole('button', { name: '取消' });
    await user.click(cancelButtons[cancelButtons.length - 1]);
    expect(editor.setPickerDriveId).toHaveBeenCalledWith(null);
  });
});
