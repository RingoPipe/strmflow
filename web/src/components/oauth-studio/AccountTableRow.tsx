import {
  FolderMinus,
  FolderPlus,
  Pencil,
  RotateCcw,
  Search,
  ShieldOff,
  Trash2,
} from 'lucide-react';
import type { AccountHealthSnapshot, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import { HealthBadge } from '../account-pool/HealthBadge';
import { Checkbox } from '../ui/FormControls';
import { CopyButton } from '../ui/CopyButton';
import { IconButton } from '../ui/IconButton';
import { MetaTag, RowActionMenu, type RowActionItem } from '../ui/PrecisionPrimitives';
import { tableTdCls } from '../ui/styles';
import { hasGcpScope, hasOrgGroupScope, isServiceAccount } from '../accounts/accountFilters';

interface AccountTableRowProps {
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

function buildAccountMenuItems({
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

function needsHealthReset(health?: AccountHealthSnapshot): boolean {
  if (!health) return false;
  return (
    health.status === 'cooling' ||
    health.status === 'dead' ||
    health.status === 'restricted' ||
    (health.denied_drives?.length ?? 0) > 0
  );
}

export function AccountMobileCard(props: AccountTableRowProps) {
  const { account, health, driveNamesById, saChecked, onToggleSa, onResetHealth, onEdit } = props;
  const isSa = isServiceAccount(account);
  const needReset = needsHealthReset(health);
  const menuItems = buildAccountMenuItems({ ...props, isSa });

  return (
    <div
      className={`p-3.5 space-y-2.5 transition-colors ${saChecked ? 'sf-row-selected' : ''}`}
      data-testid={`account-mobile-card-${account.id}`}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          {isSa && (
            <Checkbox
              aria-label={`选择 Service Account ${account.name}`}
              checked={saChecked}
              onChange={(e) => onToggleSa(account.id, e.target.checked)}
              wrapperClassName="-ml-2"
            />
          )}
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="font-medium text-sm text-ink-primary break-words">
                {account.name}
              </span>
              <MetaTag>{isSa ? 'SA' : 'OAuth'}</MetaTag>
            </div>
            <div className="mt-1 flex items-center gap-1.5 min-w-0">
              <span className="font-mono text-xs text-ink-secondary break-all">
                {account.email || '-'}
              </span>
              {account.email && <CopyButton text={account.email} label="复制" />}
            </div>
            {isSa && account.sa_project_id && (
              <div className="font-mono text-[11px] text-ink-muted break-all">
                {account.sa_project_id}
              </div>
            )}
          </div>
        </div>
        <div className="shrink-0">
          <RowActionMenu ariaLabel={`更多操作：${account.name}`} items={menuItems} />
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
        <div className="flex flex-wrap items-center gap-1.5 text-xs text-ink-secondary">
          <HealthBadge health={health} driveNamesById={driveNamesById} />
          {needReset && (
            <IconButton
              label="重置冷却/异常状态"
              onClick={() => onResetHealth(account)}
              className="text-ink-muted hover:text-ink-primary"
            >
              <RotateCcw className="h-3.5 w-3.5" />
            </IconButton>
          )}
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
        <button
          type="button"
          onClick={() => onEdit(account)}
          className="inline-flex items-center justify-center min-h-[36px] px-3 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle text-xs font-medium text-ink-secondary hover:text-ink-primary"
        >
          编辑
        </button>
      </div>
    </div>
  );
}

export function AccountTableRow(props: AccountTableRowProps) {
  const { account, health, driveNamesById, saChecked, onToggleSa, onResetHealth, onEdit } = props;
  const isSa = isServiceAccount(account);
  const needReset = needsHealthReset(health);
  const menuItems = buildAccountMenuItems({ ...props, isSa });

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
            <span className="lg:opacity-0 lg:group-hover/row:opacity-100 focus-within:opacity-100 transition-opacity duration-150">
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
          <HealthBadge health={health} driveNamesById={driveNamesById} />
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
            className="lg:opacity-0 lg:group-hover/row:opacity-100 focus:opacity-100 inline-flex items-center h-7 px-2 rounded-md border border-transparent hover:border-border-default hover:bg-surface-subtle text-xs font-medium text-ink-secondary hover:text-ink-primary transition-[opacity,color,background-color,border-color] duration-150"
          >
            编辑
          </button>
          <RowActionMenu ariaLabel={`更多操作：${account.name}`} items={menuItems} />
        </div>
      </td>
    </tr>
  );
}
