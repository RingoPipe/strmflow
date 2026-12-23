import type {
  FmEntry,
  FmMoveMigrationOpts,
  FmOpResult,
  FmStorageMedium,
} from '../../../types/filemanager';

export type TransferAction = 'copy' | 'move';

export interface TransferSource {
  medium: string;
  drive_id: string;
  item_ids: string[];
}

export interface TransferTarget {
  medium: string;
  drive_id: string;
  path: string;
  folder_id: string;
  migration?: FmMoveMigrationOpts;
}

export function buildDeleteConfirmOptions(
  activeMedium: FmStorageMedium,
  itemsToDelete: FmEntry[]
): { title: string; message: string; confirmLabel: string } {
  const isGdrive = activeMedium.medium === 'gdrive';
  const actionText = isGdrive ? '移入 Google Drive 回收站' : '永久删除';
  const names = itemsToDelete
    .slice(0, 3)
    .map((item) => item.name)
    .join('、');
  const extra = itemsToDelete.length > 3 ? ` 等共 ${itemsToDelete.length} 项` : '';
  return {
    title: isGdrive ? '移入回收站' : '永久删除确认',
    message: `确定要将「${names}${extra}」${actionText}吗？`,
    confirmLabel: isGdrive ? '移入回收站' : '确认删除',
  };
}

export function formatBatchOpFeedback(
  actionLabel: string,
  successLabel: string,
  res: Pick<FmOpResult, 'succeeded' | 'failed' | 'errors' | 'migration_summary'>
): { type: 'success' | 'error'; text: string } {
  if (res.failed > 0) {
    return {
      type: 'error',
      text: `${actionLabel}完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`,
    };
  }
  const mig = res.migration_summary;
  if (mig?.enabled) {
    const strmCount = mig.regenerated_strms + mig.rewritten_strms;
    return {
      type: 'success',
      text: `已${successLabel} ${res.succeeded} 个项目（联动搬移元数据 ${mig.moved_meta_files} 个，更新 STRM ${strmCount} 个）`,
    };
  }
  return {
    type: 'success',
    text: `已${successLabel} ${res.succeeded} 个项目`,
  };
}

export function resolveRefreshPaths(
  overridePaths: string[] | undefined,
  selectedItems: FmEntry[],
  currentPath: string
): string[] {
  if (overridePaths && overridePaths.length > 0) {
    return overridePaths;
  }
  if (selectedItems.length > 0) {
    return selectedItems.map((item) => item.path);
  }
  return [currentPath];
}

export function triggerBrowserDownload(url: string, filename?: string): void {
  const a = document.createElement('a');
  a.href = url;
  if (filename) a.download = filename;
  a.rel = 'noopener';
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  window.setTimeout(() => a.remove(), 1000);
}
