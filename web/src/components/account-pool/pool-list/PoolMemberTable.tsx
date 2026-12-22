import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  GoogleAccount,
} from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { tableTdCls, tableThCls } from '../../ui/styles';
import { DriveRoleBadge } from '../../accounts/DriveRoleBadge';
import { HealthBadge } from '../HealthBadge';

interface PoolMemberTableProps {
  members: GoogleAccount[];
  activeRoleDriveId: string;
  activeRoleDrive: DriveRecord | undefined;
  driveNamesById?: Map<string, string>;
  healthMap: Map<string, AccountHealthSnapshot>;
  roleMap: Map<string, AccountDriveRole>;
}

export function PoolMemberTable({
  members,
  activeRoleDriveId,
  activeRoleDrive,
  driveNamesById,
  healthMap,
  roleMap,
}: PoolMemberTableProps) {
  return (
    <ScrollableTable label="号池成员账号列表">
      <thead>
        <tr>
          <th scope="col" className={tableThCls}>
            成员账号
          </th>
          <th scope="col" className={tableThCls}>
            类型 / QPS
          </th>
          <th scope="col" className={tableThCls}>
            网盘角色{activeRoleDrive ? `（${activeRoleDrive.drive_name}）` : ''}
          </th>
          <th scope="col" className={tableThCls}>
            健康状态
          </th>
          <th scope="col" className={tableThCls}>
            在飞 / 累计请求
          </th>
          <th scope="col" className={tableThCls}>
            错误 / 平均延迟
          </th>
        </tr>
      </thead>
      <tbody className="sf-tbody">
        {members.length === 0 ? (
          <tr>
            <td colSpan={6} className="py-8 text-center text-xs text-ink-muted">
              该号池尚未勾选成员账号，请点击「编辑」添加
            </td>
          </tr>
        ) : (
          members.map((m) => {
            const h = healthMap.get(m.id);
            const isSa = m.auth_type === 'service_account';
            const roleRec = activeRoleDriveId
              ? roleMap.get(`${m.id}::${activeRoleDriveId}`)
              : undefined;
            return (
              <tr key={m.id} className="hover:bg-surface-subtle/50 transition-colors">
                <td className={`${tableTdCls} border-b-0`}>
                  <div className="font-medium text-ink-primary">{m.name}</div>
                  <div className="text-[11px] font-mono text-ink-muted">{m.email || '-'}</div>
                </td>
                <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                  <div className="flex items-center gap-1.5">
                    <MetaTag>{isSa ? 'SA' : 'OAuth'}</MetaTag>
                    <span className="font-mono tabular-nums text-xs text-ink-muted">
                      {m.qps_limit ? `${m.qps_limit} QPS` : '全局 QPS'}
                    </span>
                  </div>
                </td>
                <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                  <DriveRoleBadge role={roleRec} readOnlyLock={m.read_only_lock} />
                </td>
                <td className={`${tableTdCls} border-b-0 whitespace-nowrap`}>
                  <HealthBadge
                    health={h}
                    activeDriveId={activeRoleDriveId}
                    driveNamesById={driveNamesById}
                  />
                </td>
                <td
                  className={`${tableTdCls} border-b-0 font-mono tabular-nums text-xs whitespace-nowrap`}
                >
                  <span
                    className={
                      (h?.inflight ?? 0) > 0
                        ? 'text-ink-success font-semibold'
                        : 'text-ink-primary font-medium'
                    }
                  >
                    {h?.inflight ?? 0}
                  </span>{' '}
                  / <span className="text-ink-muted">{h?.total_requests ?? 0}</span>
                </td>
                <td
                  className={`${tableTdCls} border-b-0 font-mono tabular-nums text-xs whitespace-nowrap`}
                >
                  <span
                    className={
                      (h?.total_errors ?? 0) > 0 ? 'text-ink-danger font-medium' : 'text-ink-muted'
                    }
                  >
                    {h?.total_errors ?? 0} 错
                  </span>{' '}
                  · {h?.avg_latency_ms ?? 0}ms
                </td>
              </tr>
            );
          })
        )}
      </tbody>
    </ScrollableTable>
  );
}
