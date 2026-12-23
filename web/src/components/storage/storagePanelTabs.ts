import type { AppConfig } from '../../types/config';
import type { StorageTabKey } from './storageHelpers';
import type { useStoragePanel } from './useStoragePanel';

export type StoragePanelController = ReturnType<typeof useStoragePanel>;

export const STORAGE_TAB_LABELS: Record<StorageTabKey, string> = {
  rclone: 'Rclone 实例',
  shared_regex: 'Rclone 全局正则映射',
  alist: 'Alist 实例',
  mount: '掉盘检测',
};

export function buildStorageTabs(
  config: Pick<
    AppConfig,
    'rclone_targets' | 'rclone_shared_mappings' | 'alist_targets' | 'mount_checks'
  >
) {
  return [
    {
      key: 'rclone' as const,
      label: STORAGE_TAB_LABELS.rclone,
      count: config.rclone_targets.length,
    },
    {
      key: 'shared_regex' as const,
      label: STORAGE_TAB_LABELS.shared_regex,
      count: config.rclone_shared_mappings.length,
    },
    { key: 'alist' as const, label: STORAGE_TAB_LABELS.alist, count: config.alist_targets.length },
    { key: 'mount' as const, label: STORAGE_TAB_LABELS.mount, count: config.mount_checks.length },
  ];
}
