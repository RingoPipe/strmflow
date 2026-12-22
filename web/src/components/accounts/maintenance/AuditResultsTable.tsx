import { Checkbox } from '../../ui/FormControls';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { tableTdCls, tableThCls } from '../../ui/styles';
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
    <ScrollableTable
      label="账号凭证体检结果列表"
      className={`max-h-[44vh] overflow-y-auto rounded-lg border border-border-default ${stickyHeaderScrollCls}`}
    >
      <thead className="sticky top-0 z-10 bg-surface-subtle shadow-xs">
        <tr>
          <th scope="col" className={`${tableThCls} w-11 lg:w-9`}>
            选
          </th>
          <th scope="col" className={tableThCls}>
            账号
          </th>
          <th scope="col" className={tableThCls}>
            状态 / 延迟
          </th>
          <th scope="col" className={tableThCls}>
            号池与网盘绑定
          </th>
          <th scope="col" className={tableThCls}>
            检测详情
          </th>
        </tr>
      </thead>
      <tbody className="sf-tbody">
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
              <tr key={it.account_id} className="hover:bg-surface-subtle/60">
                <td className={tableTdCls}>
                  <Checkbox
                    aria-label={`选择账号 ${it.name}`}
                    disabled={lockedPrimary}
                    checked={checked && !lockedPrimary}
                    title={
                      lockedPrimary ? '该账号正在充当网盘主账号，受保护禁止批量删除' : '勾选清理'
                    }
                    onChange={(e) => onToggleAccount(it.account_id, e.target.checked)}
                    className="accent-red-600 dark:accent-red-400 text-ink-danger focus:ring-red-500 disabled:opacity-40"
                  />
                </td>
                <td className={`${tableTdCls} whitespace-nowrap`}>
                  <div className="flex items-center gap-1.5 font-medium text-slate-800 dark:text-zinc-100">
                    <span>{it.name}</span>
                    <span
                      className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                        isSa
                          ? 'border border-border-default bg-surface-subtle text-ink-secondary'
                          : 'bg-surface-subtle text-ink-secondary'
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
                          className="rounded bg-surface-subtle px-1.5 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300"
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
                        className="rounded bg-surface-warning px-1.5 py-0.5 text-[10px] font-medium text-ink-warning"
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
    </ScrollableTable>
  );
}
