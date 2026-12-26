import { Plus, RefreshCw, Save } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import type { StorageTabKey } from './storageHelpers';

interface StoragePanelHeaderActionsProps {
  tab: StorageTabKey;
  rcloneTargetsCount: number;
  refreshingRclone: boolean;
  saving: boolean;
  isDirty: boolean;
  onRefreshAllRclone: () => Promise<void>;
  onOpenAddRclone: () => void;
  onOpenAddAlist: () => void;
  onOpenAddMount: () => void;
  onSaveSharedRegex: () => Promise<void>;
}

export function StoragePanelHeaderActions({
  tab,
  rcloneTargetsCount,
  refreshingRclone,
  saving,
  isDirty,
  onRefreshAllRclone,
  onOpenAddRclone,
  onOpenAddAlist,
  onOpenAddMount,
  onSaveSharedRegex,
}: StoragePanelHeaderActionsProps) {
  if (tab === 'rclone') {
    return (
      <>
        {rcloneTargetsCount > 0 && (
          <button
            type="button"
            disabled={refreshingRclone}
            aria-busy={refreshingRclone || undefined}
            onClick={() => void onRefreshAllRclone()}
            className={btnSecondaryCls}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${refreshingRclone ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
            <span>刷新 Rclone 缓存</span>
          </button>
        )}
        <button type="button" onClick={onOpenAddRclone} className={btnPrimaryCls}>
          <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加 Rclone
        </button>
      </>
    );
  }

  if (tab === 'alist') {
    return (
      <button type="button" onClick={onOpenAddAlist} className={btnPrimaryCls}>
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加 Alist
      </button>
    );
  }

  if (tab === 'mount') {
    return (
      <button type="button" onClick={onOpenAddMount} className={btnPrimaryCls}>
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加检测组
      </button>
    );
  }

  return (
    <button
      type="button"
      disabled={saving || !isDirty}
      aria-busy={saving || undefined}
      onClick={() => void onSaveSharedRegex()}
      className={btnPrimaryCls}
    >
      <Save className="h-3.5 w-3.5" aria-hidden="true" /> {saving ? '保存中...' : '保存规则'}
    </button>
  );
}
