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

interface PoolCleanupAccessTablesProps {
  driveItems: SaCleanupReport['drive_items'];
  orgGroupMembers: SaCleanupReport['org_group_members'];
}

export function PoolCleanupAccessTables({
  driveItems,
  orgGroupMembers,
}: PoolCleanupAccessTablesProps) {
  return (
    <>
      {driveItems.length > 0 && (
        <ScrollableTable
          label="共享盘权限回收清单"
          tableClassName="w-full border-collapse text-xs"
          className={REPORT_TABLE_CONTAINER_CLS}
        >
          <thead>
            <tr>
              <th scope="col" className={CLEANUP_TH_CLS}>
                共享盘
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                类型
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                匹配邮箱
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                角色 / 状态
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {driveItems.map((it, i) => (
              <tr
                key={`${it.drive_id}-${it.permission_id}-${i}`}
                className="hover:bg-surface-subtle/80"
              >
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap font-medium`}>
                  {it.drive_name}
                </td>
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap text-ink-muted`}>
                  {it.perm_type}
                </td>
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] break-all`}>{it.email}</td>
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap`}>
                  {it.revoked ? (
                    <span className={OK_PILL_CLS}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>{it.role} · 已收回</span>
                    </span>
                  ) : it.error ? (
                    <span className={ERR_PILL_CLS}>{it.error}</span>
                  ) : (
                    <span className={WAIT_PILL_CLS}>{it.role} · 待收回</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </ScrollableTable>
      )}

      {orgGroupMembers.length > 0 && (
        <ScrollableTable
          label="域名群组待移出成员清单"
          tableClassName="w-full border-collapse text-xs"
          className={REPORT_TABLE_CONTAINER_CLS}
        >
          <thead>
            <tr>
              <th scope="col" className={CLEANUP_TH_CLS}>
                域名群组
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                待移出 SA
              </th>
              <th scope="col" className={CLEANUP_TH_CLS}>
                状态
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
            {orgGroupMembers.map((m, i) => (
              <tr key={`${m.member_email}-${i}`} className="hover:bg-surface-subtle/80">
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] whitespace-nowrap`}>
                  {m.group_email}
                </td>
                <td className={`${CLEANUP_TD_CLS} font-mono text-[11px] break-all`}>
                  {m.member_email}
                </td>
                <td className={`${CLEANUP_TD_CLS} whitespace-nowrap`}>
                  {m.removed ? (
                    <span className={OK_PILL_CLS}>
                      <Check className="h-3.5 w-3.5 shrink-0" />
                      <span>已移出</span>
                    </span>
                  ) : m.error ? (
                    <span className={ERR_PILL_CLS}>{m.error}</span>
                  ) : (
                    <span className={WAIT_PILL_CLS}>待移出</span>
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
