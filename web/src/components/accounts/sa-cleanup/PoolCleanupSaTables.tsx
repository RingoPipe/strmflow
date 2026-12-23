import { Check } from 'lucide-react';
import type { SaCleanupReport } from '../../../types/accounts';
import { ScrollableTable } from '../../ui/ScrollableTable';
import {
  CLEANUP_TD_CLS,
  CLEANUP_TH_CLS,
  ERR_PILL_CLS,
  OK_PILL_CLS,
  REPORT_TABLE_CONTAINER_CLS,
  WAIT_PILL_CLS,
} from './poolCleanupReportStyles';

interface PoolCleanupSaTablesProps {
  gcpSas: SaCleanupReport['gcp_sas'];
  localSas: SaCleanupReport['local_sas'];
}

export function PoolCleanupSaTables({ gcpSas, localSas }: PoolCleanupSaTablesProps) {
  return (
    <>
      {gcpSas.length > 0 && (
        <ScrollableTable
          label="GCP 云端 SA 清理清单"
          tableClassName="w-full border-collapse text-xs"
          className={REPORT_TABLE_CONTAINER_CLS}
        >
          <thead>
            <tr>
              <th scope="col" className={CLEANUP_TH_CLS}>
                GCP 项目
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                云端 SA 邮箱
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                云端状态
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {gcpSas.map((g, i) => (
              <tr key={`${g.project_id}-${g.sa_email}-${i}`} className="hover:bg-surface-subtle/80">
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] whitespace-nowrap`}>
                  {g.project_id}
                </td>
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] break-all`}>
                  {g.sa_email}
                </td>
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap`}>
                  {g.deleted ? (
                    <span className={OK_PILL_CLS}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已删除</span>
                    </span>
                  ) : !g.exists_in_gcp ? (
                    <span className="inline-flex items-center whitespace-nowrap rounded-full bg-surface-subtle px-2 py-0.5 text-[11px] text-ink-muted">
                      云端已不存在
                    </span>
                  ) : g.error ? (
                    <span className={ERR_PILL_CLS}>{g.error}</span>
                  ) : (
                    <span className={WAIT_PILL_CLS}>云端存在 · 待删除</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      {localSas.length > 0 && (
        <ScrollableTable
          label="本地 SA 清理清单"
          tableClassName="w-full border-collapse text-xs"
          className={REPORT_TABLE_CONTAINER_CLS}
        >
          <thead>
            <tr>
              <th scope="col" className={CLEANUP_TH_CLS}>
                本地 SA
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                邮箱
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                处理
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {localSas.map((ls) => (
              <tr key={ls.account_id} className="hover:bg-surface-subtle/80">
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap`}>{ls.name}</td>
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] break-all`}>{ls.email}</td>
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap`}>
                  {ls.deleted ? (
                    <span className={OK_PILL_CLS}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已删除</span>
                    </span>
                  ) : ls.will_delete ? (
                    <span className={WAIT_PILL_CLS}>待删除</span>
                  ) : ls.used_as_drive_primary ? (
                    <span className="inline-flex items-center whitespace-nowrap rounded border border-border-default bg-surface-subtle px-2 py-0.5 text-[11px] text-ink-secondary">
                      保护跳过（网盘主号/Push号）
                    </span>
                  ) : (
                    <span className="inline-flex items-center whitespace-nowrap rounded-full bg-surface-subtle px-2 py-0.5 text-[11px] text-slate-600 dark:text-zinc-300">
                      保护跳过（其他号池仍引用）
                    </span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}
    </>
  );
}
