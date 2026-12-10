import { Pencil, RotateCcw, Search, ShieldOff, Trash2 } from 'lucide-react';
import type { AccountHealthSnapshot, DriveRecord, GoogleAccount } from '../../types';
import { HealthBadge } from '../account-pool/poolScalePresets';
import { IconButton, btnDangerCls, btnGhostCls, tableTdCls } from '../UiPrimitives';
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

  return (
    <tr
      className={`hover:bg-slate-50 dark:hover:bg-zinc-800/60 transition-colors ${
        saChecked ? 'bg-indigo-50/40 dark:bg-indigo-950/20' : ''
      }`}
    >
      <td className={tableTdCls}>
        {isSa ? (
          <input
            type="checkbox"
            aria-label={`选择 Service Account ${account.name}`}
            checked={saChecked}
            title="勾选此 SA 参与联动清理流"
            onChange={(e) => onToggleSa(account.id, e.target.checked)}
            className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
          />
        ) : (
          <span className="text-[10px] text-ink-subtle select-none">—</span>
        )}
      </td>
      <td className={`${tableTdCls} font-semibold whitespace-nowrap`}>
        <div className="flex items-center gap-1.5">
          <span>{account.name}</span>
          <span
            className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
              isSa
                ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
            }`}
          >
            {isSa ? 'SA' : 'OAuth'}
          </span>
        </div>
      </td>
      <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
        <div>{account.email || '-'}</div>
        {isSa && account.sa_project_id && (
          <div className="text-[10px] text-ink-muted">{account.sa_project_id}</div>
        )}
      </td>
      <td className={`${tableTdCls} whitespace-nowrap`}>
        <div className="flex flex-wrap items-center gap-1.5">
          <span
            className={`rounded px-2 py-0.5 text-xs font-medium ${
              account.read_only_lock
                ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                : 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300'
            }`}
          >
            {account.read_only_lock ? '只读' : '读写'}
          </span>
          {!isSa && hasGcpScope(account) && (
            <span className="rounded bg-indigo-50 dark:bg-indigo-950/60 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300">
              GCP建号
            </span>
          )}
          {!isSa && hasOrgGroupScope(account) && (
            <span className="rounded bg-purple-50 dark:bg-purple-950/60 px-1.5 py-0.5 text-[10px] font-medium text-purple-700 dark:text-purple-300">
              组织群组
            </span>
          )}
          <span className="font-mono text-[11px] text-ink-muted">
            {account.qps_limit ? `${account.qps_limit} QPS` : '全局 QPS'}
          </span>
        </div>
      </td>
      <td className={`${tableTdCls} whitespace-nowrap`}>
        <div className="inline-flex items-center gap-1.5">
          <HealthBadge health={health} />
          {needReset && (
            <IconButton
              label="重置冷却/异常状态"
              onClick={() => onResetHealth(account)}
              className="text-ink-muted hover:text-blue-600"
            >
              <RotateCcw className="h-3.5 w-3.5" />
            </IconButton>
          )}
        </div>
      </td>
      <td className={`${tableTdCls} text-right whitespace-nowrap`}>
        <div className="inline-flex items-center gap-1.5">
          <button
            type="button"
            disabled={isScanning}
            onClick={() => onScanDrives(account.id)}
            className={btnGhostCls}
          >
            <Search className="h-3.5 w-3.5" />
            {isScanning ? '扫描中...' : '扫描共享盘'}
          </button>
          {!isSa &&
            (personalDrive ? (
              <button
                type="button"
                onClick={() => onRemovePersonalDrive(personalDrive)}
                className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-7 rounded-md border border-emerald-200 dark:border-emerald-800/80 bg-emerald-50/70 dark:bg-emerald-950/40 px-2.5 text-xs font-medium text-emerald-700 dark:text-emerald-300 hover:border-red-300 hover:bg-red-50 hover:text-red-600 dark:hover:border-red-800 dark:hover:bg-red-950/50 dark:hover:text-red-300 transition-colors"
                title="点击取消添加个人云端硬盘"
              >
                移除个人盘
              </button>
            ) : (
              <button
                type="button"
                onClick={() => onAddPersonalDrive(account.id)}
                className={btnGhostCls}
              >
                + 个人盘
              </button>
            ))}
          <button type="button" onClick={() => onEdit(account)} className={btnGhostCls}>
            <Pencil className="h-3.5 w-3.5" /> 编辑
          </button>
          {isSa && (
            <button
              type="button"
              onClick={() => onDirectCleanup(account)}
              className={btnGhostCls}
              title="无需建号池，直接联动清理此 SA 的共享盘权限 / 群组 / GCP 云端 / 号池与本地记录"
            >
              <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 清理流
            </button>
          )}
          <button
            type="button"
            aria-label={`删除账号 ${account.name}`}
            onClick={() => onDelete(account)}
            title="仅删除本地账号记录（自动移出所属号池）"
            className={btnDangerCls}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </td>
    </tr>
  );
}
