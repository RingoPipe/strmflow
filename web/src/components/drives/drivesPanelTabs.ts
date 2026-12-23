import type { DriveSubTab } from './drive-tree/driveTreeForms';

export const DRIVE_SUB_TAB_LABELS: Record<DriveSubTab, string> = {
  list: '网盘列表',
  tree: '目录树浏览与选目录',
  duplicates: '重名检测与整合',
};

export function buildDrivesTabs(drivesCount: number, duplicateGroupsCount?: number) {
  return [
    { key: 'list' as const, label: DRIVE_SUB_TAB_LABELS.list, count: drivesCount },
    { key: 'tree' as const, label: DRIVE_SUB_TAB_LABELS.tree },
    {
      key: 'duplicates' as const,
      label: DRIVE_SUB_TAB_LABELS.duplicates,
      count: duplicateGroupsCount,
    },
  ];
}
