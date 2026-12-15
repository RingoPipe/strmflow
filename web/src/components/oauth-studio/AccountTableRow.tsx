import {
  FolderMinus,
  FolderPlus,
  Pencil,
  RotateCcw,
  Search,
  ShieldOff,
  Trash2,
} from 'lucide-react';
import type { AccountHealthSnapshot, DriveRecord, GoogleAccount } from '../../types';
import { HealthBadge } from '../account-pool/poolScalePresets';
import {
  Checkbox,
  CopyButton,
  IconButton,
  MetaTag,
  RowActionMenu,
  type RowActionItem,
  tableTdCls,
} from '../UiPrimitives';
import { hasGcpScope, hasOrgGroupScope, isServiceAccount } from '../accounts/accountFilters';

interface AccountTableRowProps {
  account: GoogleAccount;
  health?: AccountHealthSnapshot;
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

export function AccountTableRow({
  account,
  health,
  personalDrive,
  saChecked,
  isScanning,
  onToggleSa,
  onResetHealth,
  onScanDrives,
  onRemovePersonalDrive,
  onAddPersonalDrive,
  onEdit,
  onDirectCleanup,
  onDelete,
}: AccountTableRowProps) {
  const isSa = isServiceAccount(account);
  const needReset = health && (health.status === 'cooling' || health.status === 'dead');

  const menuItems: RowActionItem[] = [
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

  return (
    <tr
      className={`group/row hover:bg-surface-subtle/55 transition-colors duration-100 ${
        saChecked ? 'sf-row-selected' : ''
      }`}
    >
      <td className={`${tableTdCls} !px-0 lg:!px-2 !py-0 lg:!py-1.5 text-center border-b-0`}>
        {isSa ? (
          <Checkbox
            aria-label={`选择 Service Account ${account.name}`}
            checked={saChecked}
            title="勾选此 SA 参与联动清理流"
            onChange={(e) => onToggleSa(account.id, e.target.checked)}
          />
        ) : (
          <span className="text-[11px] text-ink-subtle select-none">—</span>
        )}
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex items-center gap-2">
          <span className="font-medium text-ink-primary">{account.name}</span>
          <MetaTag>{isSa ? 'SA' : 'OAuth'}</MetaTag>
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex items-center gap-1 min-w-0">
          <span className="font-mono text-xs text-ink-secondary truncate max-w-[300px]">
            {account.email || '-'}
          </span>
          {account.email && (
            <span className="opacity-0 group-hover/row:opacity-100 focus-within:opacity-100 transition-opacity duration-150">
              <CopyButton text={account.email} label={`复制 ${account.name} 邮箱`} />
            </span>
          )}
        </div>
        {isSa && account.sa_project_id && (
          <div className="font-mono text-[11px] text-ink-muted">{account.sa_project_id}</div>
        )}
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="flex flex-wrap items-center gap-1.5 text-xs text-ink-secondary">
          <span>{account.read_only_lock ? '只读' : '读写'}</span>
          <span aria-hidden="true" className="text-ink-subtle/60">
            ·
          </span>
          <span className="font-mono text-[11.5px] text-ink-muted">
            {account.qps_limit ? `${account.qps_limit} QPS` : '全局 QPS'}
          </span>
          {!isSa && hasGcpScope(account) && <MetaTag>GCP建号</MetaTag>}
          {!isSa && hasOrgGroupScope(account) && <MetaTag>组织群组</MetaTag>}
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
        <div className="inline-flex items-center gap-1.5">
          <HealthBadge health={health} />
          {needReset && (
            <IconButton
              label="重置冷却/异常状态"
              onClick={() => onResetHealth(account)}
              className="text-ink-muted hover:text-ink-primary"
            >
              <RotateCcw className="h-3.5 w-3.5" />
            </IconButton>
          )}
        </div>
      </td>
      <td className={`${tableTdCls} border-b-0 text-center whitespace-nowrap`}>
        <div className="inline-flex items-center justify-center gap-1">
          <button
            type="button"
            onClick={() => onEdit(account)}
            className="opacity-0 group-hover/row:opacity-100 focus:opacity-100 inline-flex items-center h-7 px-2 rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-xs font-medium text-ink-secondary hover:text-ink-primary transition-[opacity,color,background-color,border-color] duration-150"
          >
            编辑
          </button>
          <RowActionMenu ariaLabel={`更多操作：${account.name}`} items={menuItems} />
        </div>
      </td>
    </tr>
  );
}
