import React, { Suspense } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { FmEntry, FmListResp, FmStorageMedium, SyncTask } from '../../types';
import { makeFmEntry, makeMedium, makeTask } from '../../test/fixtures';
import type { PaneLocation } from './fileManagerTypes';
import type { FilePaneController } from './hooks/useFilePaneState';
import { FilePaneModals } from './FilePaneModals';

interface TransferTarget {
  medium: string;
  drive_id: string;
  path: string;
  folder_id: string;
}

interface CapturedMkdirProps {
  open?: boolean;
  name: string;
  busy: boolean;
  error?: React.ReactNode;
  onNameChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

interface CapturedSingleRenameProps {
  open?: boolean;
  originalName: string;
  draft: string;
  busy: boolean;
  error?: React.ReactNode;
  onDraftChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

interface CapturedPreviewEditProps {
  open?: boolean;
  medium: string;
  driveId: string;
  item: FmEntry;
  readOnly: boolean;
  onClose: () => void;
  onSaved: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

interface CapturedBatchRenameProps {
  open?: boolean;
  medium: string;
  driveId: string;
  items: FmEntry[];
  onClose: () => void;
  onDone: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

interface CapturedTargetDirPickerProps {
  open?: boolean;
  action: 'copy' | 'move';
  itemCount: number;
  media: FmStorageMedium[];
  initialMediumId: string;
  onClose: () => void;
  onConfirm: (target: TransferTarget) => void;
}

interface CapturedSyncCloudProps {
  open?: boolean;
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

interface CapturedCompareStrmProps {
  open?: boolean;
  driveId: string;
  folderId: string;
  cloudPath: string;
  tasks: SyncTask[];
  onClose: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

interface CapturedLocalOrganizeProps {
  open?: boolean;
  rootPath: string;
  onClose: () => void;
  onDone: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

const captured = {
  mkdir: null as CapturedMkdirProps | null,
  singleRename: null as CapturedSingleRenameProps | null,
  previewEdit: null as CapturedPreviewEditProps | null,
  batchRename: null as CapturedBatchRenameProps | null,
  targetDirPicker: null as CapturedTargetDirPickerProps | null,
  syncCloud: null as CapturedSyncCloudProps | null,
  compareStrm: null as CapturedCompareStrmProps | null,
  localOrganize: null as CapturedLocalOrganizeProps | null,
};

const sampleTarget: TransferTarget = {
  medium: 'local',
  drive_id: '',
  path: '/data/archive',
  folder_id: '/data/archive',
};

vi.mock('../ui/LazyModalSlot', () => ({
  LazyModalSlot: ({
    loader,
    label,
    onClose,
    render: renderModal,
  }: {
    loader: { getComponent: () => React.ComponentType };
    label: string;
    onClose: () => void;
    render: (Component: React.ComponentType) => React.ReactNode;
  }) => {
    const LazyComponent = loader.getComponent();
    return (
      <div data-testid={`slot-${label}`} data-slot-label={label}>
        <button type="button" data-testid={`slot-close-${label}`} onClick={onClose}>
          slot-close
        </button>
        <Suspense fallback={null}>{renderModal(LazyComponent)}</Suspense>
      </div>
    );
  },
}));

vi.mock('./modals/MkdirModal', () => ({
  MkdirModal: (props: CapturedMkdirProps) => {
    captured.mkdir = props;
    return (
      <div data-testid="modal-mkdir">
        <button type="button" onClick={() => props.onNameChange('NewFolder')}>
          mkdir-change
        </button>
        <button
          type="button"
          onClick={() => props.onSubmit({ preventDefault: vi.fn() } as unknown as React.FormEvent)}
        >
          mkdir-submit
        </button>
        <button type="button" onClick={props.onClose}>
          mkdir-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/SingleRenameModal', () => ({
  SingleRenameModal: (props: CapturedSingleRenameProps) => {
    captured.singleRename = props;
    return (
      <div data-testid="modal-single-rename">
        <button type="button" onClick={() => props.onDraftChange('Renamed.mkv')}>
          rename-change
        </button>
        <button
          type="button"
          onClick={() => props.onSubmit({ preventDefault: vi.fn() } as unknown as React.FormEvent)}
        >
          rename-submit
        </button>
        <button type="button" onClick={props.onClose}>
          rename-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/PreviewEditModal', () => ({
  PreviewEditModal: (props: CapturedPreviewEditProps) => {
    captured.previewEdit = props;
    return (
      <div data-testid="modal-preview-edit">
        <button type="button" onClick={props.onSaved}>
          preview-save
        </button>
        <button type="button" onClick={props.onClose}>
          preview-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/BatchRenameModal', () => ({
  BatchRenameModal: (props: CapturedBatchRenameProps) => {
    captured.batchRename = props;
    return (
      <div data-testid="modal-batch-rename">
        <button type="button" onClick={props.onDone}>
          batch-done
        </button>
        <button type="button" onClick={props.onClose}>
          batch-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/TargetDirPickerModal', () => ({
  TargetDirPickerModal: (props: CapturedTargetDirPickerProps) => {
    captured.targetDirPicker = props;
    return (
      <div data-testid="modal-target-picker">
        <button type="button" onClick={() => props.onConfirm(sampleTarget)}>
          picker-confirm
        </button>
        <button type="button" onClick={props.onClose}>
          picker-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/SyncCloudModal', () => ({
  SyncCloudModal: (props: CapturedSyncCloudProps) => {
    captured.syncCloud = props;
    return (
      <div data-testid="modal-sync-cloud">
        <button type="button" onClick={() => props.onDone?.()}>
          sync-done
        </button>
        <button type="button" onClick={props.onClose}>
          sync-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/CompareStrmModal', () => ({
  CompareStrmModal: (props: CapturedCompareStrmProps) => {
    captured.compareStrm = props;
    return (
      <div data-testid="modal-compare-strm">
        <button type="button" onClick={props.onClose}>
          compare-close
        </button>
      </div>
    );
  },
}));

vi.mock('./modals/LocalOrganizeModal', () => ({
  LocalOrganizeModal: (props: CapturedLocalOrganizeProps) => {
    captured.localOrganize = props;
    return (
      <div data-testid="modal-local-organize">
        <button type="button" onClick={props.onDone}>
          organize-done
        </button>
        <button type="button" onClick={props.onClose}>
          organize-close
        </button>
      </div>
    );
  },
}));

const localMedium = makeMedium({
  id: 'local:/data/strm',
  medium: 'local',
  group: 'local',
  drive_id: '',
});

const gdriveMedium = makeMedium({
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  drive_id: 'drv-1',
  label: 'Team Drive',
  subtitle: '/Movies',
  root_path: '/',
});

const sampleEntries: FmEntry[] = [
  makeFmEntry({ id: 'item-1', name: 'Episode01.mkv', path: '/Movies/Episode01.mkv' }),
  makeFmEntry({ id: 'item-2', name: 'Episode02.mkv', path: '/Movies/Episode02.mkv' }),
];

const sampleTasks: SyncTask[] = [makeTask({ id: 'task-1', drive_id: 'drv-1' })];

const localListing: FmListResp = {
  medium: 'local',
  drive_id: '',
  current_path: '/data/strm/Movies',
  current_id: '/data/strm/Movies',
  source: 'local',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/data/strm/Movies', id: '/data/strm/Movies' }],
  entries: sampleEntries,
};

const gdriveListing: FmListResp = {
  medium: 'gdrive',
  drive_id: 'drv-1',
  current_path: '/Movies',
  current_id: 'folder-movies',
  source: 'gdrive',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/Movies', id: 'folder-movies' }],
  entries: sampleEntries,
};

const samplePeerLocation: PaneLocation = {
  mediumId: 'local:/data/archive',
  medium: 'local',
  driveId: '',
  path: '/data/archive',
  folderId: '/data/archive',
  readOnly: false,
};

function createMockController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  const base = {
    media: [localMedium, gdriveMedium],
    tasks: sampleTasks,
    onAnyPaneShouldReload: vi.fn(),
    notify: vi.fn(),
    activeMedium: localMedium,
    listing: localListing,
    showMkdir: false,
    setShowMkdir: vi.fn(),
    mkdirName: '',
    setMkdirName: vi.fn(),
    mkdirBusy: false,
    mkdirError: '',
    setMkdirError: vi.fn(),
    renameTarget: null,
    setRenameTarget: vi.fn(),
    renameDraft: '',
    setRenameDraft: vi.fn(),
    renameBusy: false,
    renameError: '',
    setRenameError: vi.fn(),
    previewTarget: null,
    setPreviewTarget: vi.fn(),
    showBatchRename: false,
    setShowBatchRename: vi.fn(),
    transferAction: null,
    setTransferAction: vi.fn(),
    showSyncModal: false,
    setShowSyncModal: vi.fn(),
    showCompareStrm: false,
    setShowCompareStrm: vi.fn(),
    showLocalOrganize: false,
    setShowLocalOrganize: vi.fn(),
    peerLocation: null,
    selectedItems: [],
    readOnly: false,
    isGdrive: false,
    handleTransferSelectedTo: vi.fn().mockResolvedValue(undefined),
    handleMkdir: vi.fn().mockResolvedValue(undefined),
    handleSingleRename: vi.fn().mockResolvedValue(undefined),
    suggestedLocalOutputDir: undefined,
  };

  return { ...base, ...overrides } as unknown as FilePaneController;
}

describe('FilePaneModals', () => {
  beforeEach(() => {
    captured.mkdir = null;
    captured.singleRename = null;
    captured.previewEdit = null;
    captured.batchRename = null;
    captured.targetDirPicker = null;
    captured.syncCloud = null;
    captured.compareStrm = null;
    captured.localOrganize = null;
  });

  it('renders no modals when all modal flags and targets are inactive', () => {
    render(<FilePaneModals ctrl={createMockController()} />);

    expect(screen.queryByTestId('modal-mkdir')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-single-rename')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-preview-edit')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-batch-rename')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-target-picker')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-sync-cloud')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-compare-strm')).not.toBeInTheDocument();
    expect(screen.queryByTestId('modal-local-organize')).not.toBeInTheDocument();
  });

  it('wires MkdirModal props, error clearing on change, submit, and close', async () => {
    const user = userEvent.setup();
    const ctrlNoErr = createMockController({
      showMkdir: true,
      mkdirName: 'Season 1',
      mkdirBusy: true,
      mkdirError: '',
    });

    const { rerender } = render(<FilePaneModals ctrl={ctrlNoErr} />);

    expect(screen.getByTestId('modal-mkdir')).toBeInTheDocument();
    expect(captured.mkdir?.open).toBe(true);
    expect(captured.mkdir?.name).toBe('Season 1');
    expect(captured.mkdir?.busy).toBe(true);
    expect(captured.mkdir?.error).toBeUndefined();

    await user.click(screen.getByRole('button', { name: 'mkdir-change' }));
    expect(ctrlNoErr.setMkdirName).toHaveBeenCalledWith('NewFolder');
    expect(ctrlNoErr.setMkdirError).not.toHaveBeenCalled();

    const ctrlWithErr = createMockController({
      showMkdir: true,
      mkdirName: 'Season 1',
      mkdirBusy: false,
      mkdirError: '目录已存在',
    });
    rerender(<FilePaneModals ctrl={ctrlWithErr} />);

    expect(captured.mkdir?.error).toBe('目录已存在');

    await user.click(screen.getByRole('button', { name: 'mkdir-change' }));
    expect(ctrlWithErr.setMkdirName).toHaveBeenCalledWith('NewFolder');
    expect(ctrlWithErr.setMkdirError).toHaveBeenCalledWith('');

    await user.click(screen.getByRole('button', { name: 'mkdir-submit' }));
    expect(ctrlWithErr.handleMkdir).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'mkdir-close' }));
    expect(ctrlWithErr.setShowMkdir).toHaveBeenCalledWith(false);
    expect(ctrlWithErr.setMkdirError).toHaveBeenCalledWith('');
  });

  it('wires SingleRenameModal props, error clearing on draft change, submit, and close', async () => {
    const user = userEvent.setup();
    const target = sampleEntries[0];
    const ctrlNoErr = createMockController({
      renameTarget: target,
      renameDraft: 'Draft.mkv',
      renameBusy: true,
      renameError: '',
    });

    const { rerender } = render(<FilePaneModals ctrl={ctrlNoErr} />);

    expect(screen.getByTestId('modal-single-rename')).toBeInTheDocument();
    expect(captured.singleRename?.open).toBe(true);
    expect(captured.singleRename?.originalName).toBe('Episode01.mkv');
    expect(captured.singleRename?.draft).toBe('Draft.mkv');
    expect(captured.singleRename?.busy).toBe(true);
    expect(captured.singleRename?.error).toBeUndefined();

    await user.click(screen.getByRole('button', { name: 'rename-change' }));
    expect(ctrlNoErr.setRenameDraft).toHaveBeenCalledWith('Renamed.mkv');
    expect(ctrlNoErr.setRenameError).not.toHaveBeenCalled();

    const ctrlWithErr = createMockController({
      renameTarget: target,
      renameDraft: 'Draft.mkv',
      renameBusy: false,
      renameError: '名称冲突',
    });
    rerender(<FilePaneModals ctrl={ctrlWithErr} />);

    expect(captured.singleRename?.error).toBe('名称冲突');

    await user.click(screen.getByRole('button', { name: 'rename-change' }));
    expect(ctrlWithErr.setRenameDraft).toHaveBeenCalledWith('Renamed.mkv');
    expect(ctrlWithErr.setRenameError).toHaveBeenCalledWith('');

    await user.click(screen.getByRole('button', { name: 'rename-submit' }));
    expect(ctrlWithErr.handleSingleRename).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'rename-close' }));
    expect(ctrlWithErr.setRenameTarget).toHaveBeenCalledWith(null);
    expect(ctrlWithErr.setRenameError).toHaveBeenCalledWith('');
  });

  it('gates PreviewEditModal on previewTarget and activeMedium and wires save and close callbacks', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          previewTarget: sampleEntries[0],
          activeMedium: undefined,
        })}
      />
    );
    expect(screen.queryByTestId('modal-preview-edit')).not.toBeInTheDocument();

    const ctrl = createMockController({
      previewTarget: sampleEntries[0],
      activeMedium: gdriveMedium,
      readOnly: true,
    });
    rerender(<FilePaneModals ctrl={ctrl} />);

    expect(await screen.findByTestId('modal-preview-edit')).toBeInTheDocument();
    expect(captured.previewEdit?.open).toBe(true);
    expect(captured.previewEdit?.medium).toBe('gdrive');
    expect(captured.previewEdit?.driveId).toBe('drv-1');
    expect(captured.previewEdit?.item).toBe(sampleEntries[0]);
    expect(captured.previewEdit?.readOnly).toBe(true);
    expect(captured.previewEdit?.notify).toBe(ctrl.notify);

    await user.click(screen.getByRole('button', { name: 'preview-save' }));
    expect(ctrl.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'preview-close' }));
    await user.click(screen.getByTestId('slot-close-文件预览'));
    expect(ctrl.setPreviewTarget).toHaveBeenCalledTimes(2);
    expect(ctrl.setPreviewTarget).toHaveBeenNthCalledWith(1, null);
    expect(ctrl.setPreviewTarget).toHaveBeenNthCalledWith(2, null);
  });

  it('gates BatchRenameModal on showBatchRename, activeMedium, and non-empty selectedItems', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          showBatchRename: true,
          activeMedium: localMedium,
          selectedItems: [],
        })}
      />
    );
    expect(screen.queryByTestId('modal-batch-rename')).not.toBeInTheDocument();

    const ctrl = createMockController({
      showBatchRename: true,
      activeMedium: gdriveMedium,
      selectedItems: sampleEntries,
    });
    rerender(<FilePaneModals ctrl={ctrl} />);

    expect(await screen.findByTestId('modal-batch-rename')).toBeInTheDocument();
    expect(captured.batchRename?.open).toBe(true);
    expect(captured.batchRename?.medium).toBe('gdrive');
    expect(captured.batchRename?.driveId).toBe('drv-1');
    expect(captured.batchRename?.items).toEqual(sampleEntries);
    expect(captured.batchRename?.notify).toBe(ctrl.notify);

    await user.click(screen.getByRole('button', { name: 'batch-done' }));
    expect(ctrl.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'batch-close' }));
    await user.click(screen.getByTestId('slot-close-批量重命名'));
    expect(ctrl.setShowBatchRename).toHaveBeenCalledTimes(2);
    expect(ctrl.setShowBatchRename).toHaveBeenNthCalledWith(1, false);
    expect(ctrl.setShowBatchRename).toHaveBeenNthCalledWith(2, false);
  });

  it('wires TargetDirPickerModal labels for move vs copy, peerLocation fallback, and confirm/close', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          transferAction: 'move',
          activeMedium: localMedium,
          selectedItems: [],
        })}
      />
    );
    expect(screen.queryByTestId('modal-target-picker')).not.toBeInTheDocument();

    const moveCtrl = createMockController({
      transferAction: 'move',
      activeMedium: gdriveMedium,
      selectedItems: sampleEntries,
      peerLocation: samplePeerLocation,
    });
    rerender(<FilePaneModals ctrl={moveCtrl} />);

    expect(await screen.findByTestId('modal-target-picker')).toBeInTheDocument();
    expect(screen.getByTestId('slot-移动项目到目标位置')).toHaveAttribute(
      'data-slot-label',
      '移动项目到目标位置'
    );
    expect(captured.targetDirPicker?.action).toBe('move');
    expect(captured.targetDirPicker?.itemCount).toBe(2);
    expect(captured.targetDirPicker?.media).toEqual([localMedium, gdriveMedium]);
    expect(captured.targetDirPicker?.initialMediumId).toBe('local:/data/archive');

    await user.click(screen.getByRole('button', { name: 'picker-confirm' }));
    expect(moveCtrl.handleTransferSelectedTo).toHaveBeenCalledWith('move', sampleTarget);

    await user.click(screen.getByRole('button', { name: 'picker-close' }));
    await user.click(screen.getByTestId('slot-close-移动项目到目标位置'));
    expect(moveCtrl.setTransferAction).toHaveBeenCalledTimes(2);
    expect(moveCtrl.setTransferAction).toHaveBeenNthCalledWith(1, null);
    expect(moveCtrl.setTransferAction).toHaveBeenNthCalledWith(2, null);

    const copyCtrl = createMockController({
      transferAction: 'copy',
      activeMedium: gdriveMedium,
      selectedItems: [sampleEntries[0]],
      peerLocation: null,
    });
    rerender(<FilePaneModals ctrl={copyCtrl} />);

    expect(await screen.findByTestId('modal-target-picker')).toBeInTheDocument();
    expect(screen.getByTestId('slot-复制项目到目标位置')).toHaveAttribute(
      'data-slot-label',
      '复制项目到目标位置'
    );
    expect(captured.targetDirPicker?.action).toBe('copy');
    expect(captured.targetDirPicker?.itemCount).toBe(1);
    expect(captured.targetDirPicker?.initialMediumId).toBe('gdrive:drv-1');

    await user.click(screen.getByRole('button', { name: 'picker-confirm' }));
    expect(copyCtrl.handleTransferSelectedTo).toHaveBeenCalledWith('copy', sampleTarget);
  });

  it('gates SyncCloudModal on isGdrive and selectedItems and wires props and callbacks', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          showSyncModal: true,
          activeMedium: localMedium,
          isGdrive: false,
          selectedItems: sampleEntries,
        })}
      />
    );
    expect(screen.queryByTestId('modal-sync-cloud')).not.toBeInTheDocument();

    rerender(
      <FilePaneModals
        ctrl={createMockController({
          showSyncModal: true,
          activeMedium: gdriveMedium,
          isGdrive: true,
          selectedItems: [],
        })}
      />
    );
    expect(screen.queryByTestId('modal-sync-cloud')).not.toBeInTheDocument();

    const ctrl = createMockController({
      showSyncModal: true,
      activeMedium: gdriveMedium,
      isGdrive: true,
      selectedItems: sampleEntries,
      suggestedLocalOutputDir: '/data/strm/Peer',
    });
    rerender(<FilePaneModals ctrl={ctrl} />);

    expect(await screen.findByTestId('modal-sync-cloud')).toBeInTheDocument();
    expect(captured.syncCloud?.open).toBe(true);
    expect(captured.syncCloud?.driveId).toBe('drv-1');
    expect(captured.syncCloud?.selectedItems).toEqual(sampleEntries);
    expect(captured.syncCloud?.tasks).toEqual(sampleTasks);
    expect(captured.syncCloud?.defaultOutputDir).toBe('/data/strm/Peer');
    expect(captured.syncCloud?.notify).toBe(ctrl.notify);

    await user.click(screen.getByRole('button', { name: 'sync-done' }));
    expect(ctrl.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'sync-close' }));
    await user.click(screen.getByTestId('slot-close-同步到本地'));
    expect(ctrl.setShowSyncModal).toHaveBeenCalledTimes(2);
    expect(ctrl.setShowSyncModal).toHaveBeenNthCalledWith(1, false);
    expect(ctrl.setShowSyncModal).toHaveBeenNthCalledWith(2, false);
  });

  it('gates CompareStrmModal on isGdrive and listing and wires props and close callbacks', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          showCompareStrm: true,
          activeMedium: localMedium,
          isGdrive: false,
          listing: localListing,
        })}
      />
    );
    expect(screen.queryByTestId('modal-compare-strm')).not.toBeInTheDocument();

    rerender(
      <FilePaneModals
        ctrl={createMockController({
          showCompareStrm: true,
          activeMedium: gdriveMedium,
          isGdrive: true,
          listing: null,
        })}
      />
    );
    expect(screen.queryByTestId('modal-compare-strm')).not.toBeInTheDocument();

    const ctrl = createMockController({
      showCompareStrm: true,
      activeMedium: gdriveMedium,
      isGdrive: true,
      listing: gdriveListing,
    });
    rerender(<FilePaneModals ctrl={ctrl} />);

    expect(await screen.findByTestId('modal-compare-strm')).toBeInTheDocument();
    expect(captured.compareStrm?.open).toBe(true);
    expect(captured.compareStrm?.driveId).toBe('drv-1');
    expect(captured.compareStrm?.folderId).toBe('folder-movies');
    expect(captured.compareStrm?.cloudPath).toBe('/Movies');
    expect(captured.compareStrm?.tasks).toEqual(sampleTasks);
    expect(captured.compareStrm?.notify).toBe(ctrl.notify);

    await user.click(screen.getByRole('button', { name: 'compare-close' }));
    await user.click(screen.getByTestId('slot-close-网盘与本地 STRM 对照'));
    expect(ctrl.setShowCompareStrm).toHaveBeenCalledTimes(2);
    expect(ctrl.setShowCompareStrm).toHaveBeenNthCalledWith(1, false);
    expect(ctrl.setShowCompareStrm).toHaveBeenNthCalledWith(2, false);
  });

  it('gates LocalOrganizeModal on !isGdrive and listing and wires props and callbacks', async () => {
    const user = userEvent.setup();
    const { rerender } = render(
      <FilePaneModals
        ctrl={createMockController({
          showLocalOrganize: true,
          activeMedium: gdriveMedium,
          isGdrive: true,
          listing: gdriveListing,
        })}
      />
    );
    expect(screen.queryByTestId('modal-local-organize')).not.toBeInTheDocument();

    rerender(
      <FilePaneModals
        ctrl={createMockController({
          showLocalOrganize: true,
          activeMedium: localMedium,
          isGdrive: false,
          listing: null,
        })}
      />
    );
    expect(screen.queryByTestId('modal-local-organize')).not.toBeInTheDocument();

    const ctrl = createMockController({
      showLocalOrganize: true,
      activeMedium: localMedium,
      isGdrive: false,
      listing: localListing,
    });
    rerender(<FilePaneModals ctrl={ctrl} />);

    expect(await screen.findByTestId('modal-local-organize')).toBeInTheDocument();
    expect(captured.localOrganize?.open).toBe(true);
    expect(captured.localOrganize?.rootPath).toBe('/data/strm/Movies');
    expect(captured.localOrganize?.notify).toBe(ctrl.notify);

    await user.click(screen.getByRole('button', { name: 'organize-done' }));
    expect(ctrl.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: 'organize-close' }));
    await user.click(screen.getByTestId('slot-close-本地目录整理'));
    expect(ctrl.setShowLocalOrganize).toHaveBeenCalledTimes(2);
    expect(ctrl.setShowLocalOrganize).toHaveBeenNthCalledWith(1, false);
    expect(ctrl.setShowLocalOrganize).toHaveBeenNthCalledWith(2, false);
  });
});
