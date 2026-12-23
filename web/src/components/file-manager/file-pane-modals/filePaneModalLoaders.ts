import { createRetryableLazy } from '../../shell/retryableLazy';

export const FILE_PANE_MODAL_CONTEXT_DESCRIPTION = '当前文件列表与选中状态已保留';

export const batchRenameModalLoader = createRetryableLazy(() =>
  import('../modals/BatchRenameModal').then((m) => ({ default: m.BatchRenameModal }))
);

export const compareStrmModalLoader = createRetryableLazy(() =>
  import('../modals/CompareStrmModal').then((m) => ({ default: m.CompareStrmModal }))
);

export const previewEditModalLoader = createRetryableLazy(() =>
  import('../modals/PreviewEditModal').then((m) => ({ default: m.PreviewEditModal }))
);

export const localOrganizeModalLoader = createRetryableLazy(() =>
  import('../modals/LocalOrganizeModal').then((m) => ({ default: m.LocalOrganizeModal }))
);

export const syncCloudModalLoader = createRetryableLazy(() =>
  import('../modals/SyncCloudModal').then((m) => ({ default: m.SyncCloudModal }))
);

export const targetDirPickerModalLoader = createRetryableLazy(() =>
  import('../modals/TargetDirPickerModal').then((m) => ({ default: m.TargetDirPickerModal }))
);
