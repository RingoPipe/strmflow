import { FolderMinus, FolderPlus, Pencil, Search, ShieldOff, Trash2 } from 'lucide-react';
import type { AccountHealthSnapshot, GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import type { RowActionItem } from '../../ui/PrecisionPrimitives';

export interface AccountTableRowProps {
  account: GoogleAccount;
  health?: AccountHealthSnapshot;
  driveNamesById?: Map<string, string>;
  personalDrive?: DriveRecord;
  saChecked: boolean;
  isScanning: boolean;
  onToggleSa: (accountId: string, checked: boolean) => void;
  onResetHealth: (account: GoogleAccount) => Promise<void>;
  onScanDrives: (accountId: string) => Promise<void>;
  onRemovePersonalDrive: (drive: DriveRecord) => Promise<void>;
  onAddPersonalDrive: (accountId: string) => Promise<void>;
  onEdit: (account: GoogleAccount) => void;
  onDirectCleanup: (account: GoogleAccount) => void;
  onDelete: (account: GoogleAccount) => Promise<void>;
}

export function buildAccountMenuItems({
  account,
  isSa,
  personalDrive,
  isScanning,
  onScanDrives,
  onRemovePersonalDrive,
  onAddPersonalDrive,
  onEdit,
  onDirectCleanup,
  onDelete,
}: Pick<
  AccountTableRowProps,
  | 'account'
  | 'personalDrive'
  | 'isScanning'
  | 'onScanDrives'
  | 'onRemovePersonalDrive'
  | 'onAddPersonalDrive'
  | 'onEdit'
  | 'onDirectCleanup'
  | 'onDelete'
> & { isSa: boolean }): RowActionItem[] {
  return [
    {
      key: 'scan',
      label: isScanning ? '扫描共享盘中...' : '扫描共享盘',
      icon: <Search className="h-3.5 w-3.5" aria-hidden="true" />,
      disabled: isScanning,
      onSelect: () => {
        void onScanDrives(account.id);
      },
    },
    ...(!isSa
      ? [
          personalDrive
            ? {
                key: 'remove-personal',
                label: '移除个人盘',
                icon: <FolderMinus className="h-3.5 w-3.5" aria-hidden="true" />,
                onSelect: () => {
                  void onRemovePersonalDrive(personalDrive);
                },
              }
            : {
                key: 'add-personal',
                label: '挂载个人盘',
                icon: <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />,
                onSelect: () => {
                  void onAddPersonalDrive(account.id);
                },
              },
        ]
      : []),
    {
      key: 'edit',
      label: '编辑凭证与配额',
      icon: <Pencil className="h-3.5 w-3.5" aria-hidden="true" />,
      onSelect: () => onEdit(account),
    },
    ...(isSa
      ? [
          {
            key: 'cleanup',
            label: '清理流（共享盘/群组/SA）',
            icon: <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />,
            onSelect: () => onDirectCleanup(account),
          },
        ]
      : []),
    {
      key: 'delete',
      label: '删除本地账号',
      icon: <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />,
      danger: true,
      separatorBefore: true,
      onSelect: () => {
        void onDelete(account);
      },
    },
  ];
}

export function needsHealthReset(health?: AccountHealthSnapshot): boolean {
  if (!health) return false;
  return (
    health.status === 'cooling' ||
    health.status === 'dead' ||
    health.status === 'restricted' ||
    (health.denied_drives?.length ?? 0) > 0
  );
}
