import { tableTdCls, tableThCls } from '../../UiPrimitives';
import { stickyHeaderScrollCls } from '../../ui/styles';
import {
  auditStatusBadge,
  type AccountAuditItem,
  type AuditCleanupMode,
  type AuditFilterMode,
} from './auditHelpers';

interface AuditResultsTableProps {
  items: AccountAuditItem[];
  filterMode: AuditFilterMode;
  cleanupMode: AuditCleanupMode;
  selectedSet: Set<string>;
  onToggleAccount: (accountId: string, checked: boolean) => void;
}

export function AuditResultsTable({
  items,
  filterMode,
  cleanupMode,
  selectedSet,
  onToggleAccount,
}: AuditResultsTableProps) {
  return (
    <div
      className={`max-h-[44vh] overflow-y-auto rounded-lg border border-slate-200 dark:border-zinc-800 ${stickyHeaderScrollCls}`}
    >
      <table className="w-full border-collapse">
        <thead className="sticky top-0 z-10 bg-slate-50 dark:bg-zinc-900 shadow-xs">
          <tr>
            <th className={`${tableThCls} w-9`}>选</th>
            <th className={tableThCls}>账号</th>
            <th className={tableThCls}>状态 / 延迟</th>
            <th className={tableThCls}>号池与网盘绑定</th>
            <th className={tableThCls}>检测详情</th>
          </tr>
        </thead>
        <tbody>
          {items.length === 0 ? (
            <tr>
              <td colSpan={5} className="py-10 text-center text-ink-muted">
                {filterMode === 'abnormal'
                  ? '全部账号凭证均正常，未检测到失效账号'
                  : '当前筛选下没有记录'}
              </td>
            </tr>
          ) : (
            items.map((it) => {
              const badge = auditStatusBadge(it.status);
              const checked = selectedSet.has(it.account_id);
              const isSa = it.auth_type === 'service_account';
              const lockedPrimary = cleanupMode === 'delete_accounts' && it.is_drive_primary;
              return (
                <tr
                  key={it.account_id}
                  className="border-t border-slate-100 dark:border-zinc-800/80 hover:bg-slate-50/70 dark:hover:bg-zinc-800/40"
                >
                  <td className={tableTdCls}>
                    <input
                      type="checkbox"
                      aria-label={`选择账号 ${it.name}`}
                      disabled={lockedPrimary}
                      checked={checked && !lockedPrimary}
                      title={
                        lockedPrimary ? '该账号正在充当网盘主账号，受保护禁止批量删除' : '勾选清理'
                      }
                      onChange={(e) => onToggleAccount(it.account_id, e.target.checked)}
                      className="rounded border-slate-300 text-red-600 focus:ring-red-500 disabled:opacity-40"
                    />
                  </td>
                  <td className={`${tableTdCls} whitespace-nowrap`}>
                    <div className="flex items-center gap-1.5 font-medium text-slate-800 dark:text-zinc-100">
                      <span>{it.name}</span>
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
                    <div className="font-mono text-[11px] text-ink-muted">{it.email || '-'}</div>
                  </td>
                  <td className={`${tableTdCls} whitespace-nowrap`}>
                    <span
                      className={`inline-block rounded px-2 py-0.5 text-[11px] font-medium ${badge.cls}`}
                    >
                      {badge.label}
                    </span>
                    <div className="mt-0.5 font-mono text-[10px] text-ink-muted tabular-nums">
                      {it.latency_ms} ms
                    </div>
                  </td>
                  <td className={tableTdCls}>
                    <div className="flex flex-wrap gap-1">
                      {it.pool_names.length > 0 ? (
                        it.pool_names.map((pn) => (
                          <span
                            key={pn}
                            className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300"
                          >
                            池：{pn}
                          </span>
                        ))
                      ) : (
                        <span className="text-[10px] text-ink-muted">未入池</span>
                      )}
                      {it.bound_drives.map((bd) => (
                        <span
                          key={bd}
                          className="rounded bg-amber-100 dark:bg-amber-950/60 px-1.5 py-0.5 text-[10px] font-medium text-amber-800 dark:text-amber-300"
                        >
                          绑定：{bd}
                        </span>
                      ))}
                    </div>
                  </td>
                  <td className={`${tableTdCls} max-w-md`}>
                    <div className="text-[11px] text-slate-600 dark:text-zinc-300 break-words leading-relaxed">
                      {it.reason}
                    </div>
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    </div>
  );
}
