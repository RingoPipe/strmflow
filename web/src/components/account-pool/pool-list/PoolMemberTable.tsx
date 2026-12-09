import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  DriveRecord,
  GoogleAccount,
} from '../../../types';
import { tableTdCls, tableThCls } from '../../UiPrimitives';
import { DriveRoleBadge, HealthBadge } from '../poolScalePresets';

export interface PoolMemberTableProps {
  members: GoogleAccount[];
  activeRoleDriveId: string;
  activeRoleDrive: DriveRecord | undefined;
  healthMap: Map<string, AccountHealthSnapshot>;
  roleMap: Map<string, AccountDriveRole>;
}

export function PoolMemberTable({
  members,
  activeRoleDriveId,
  activeRoleDrive,
  healthMap,
  roleMap,
}: PoolMemberTableProps) {
  return (
    <div className="overflow-x-auto">
      <table className="w-full border-collapse">
        <thead>
          <tr>
            <th className={tableThCls}>成员账号</th>
            <th className={tableThCls}>类型 / QPS</th>
            <th className={tableThCls}>
              网盘角色{activeRoleDrive ? `（${activeRoleDrive.drive_name}）` : ''}
            </th>
            <th className={tableThCls}>健康状态</th>
            <th className={tableThCls}>在飞 / 累计请求</th>
            <th className={tableThCls}>错误 / 平均延迟</th>
          </tr>
        </thead>
        <tbody>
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
                <tr
                  key={m.id}
                  className="hover:bg-slate-50 dark:hover:bg-zinc-800/50 transition-colors"
                >
                  <td className={tableTdCls}>
                    <div className="font-medium text-slate-800 dark:text-zinc-200">{m.name}</div>
                    <div className="text-[11px] font-mono text-ink-muted">{m.email || '-'}</div>
                  </td>
                  <td className={`${tableTdCls} whitespace-nowrap`}>
                    <div className="flex items-center gap-1.5">
                      <span
                        className={`rounded px-1.5 py-0.5 text-[11px] font-medium ${
                          isSa
                            ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                            : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
                        }`}
                      >
                        {isSa ? 'SA' : 'OAuth'}
                      </span>
                      <span className="font-mono text-xs text-ink-muted">
                        {m.qps_limit ? `${m.qps_limit} QPS` : '全局 QPS'}
                      </span>
                    </div>
                  </td>
                  <td className={`${tableTdCls} whitespace-nowrap`}>
                    <DriveRoleBadge role={roleRec} readOnlyLock={m.read_only_lock} />
                  </td>
                  <td className={`${tableTdCls} whitespace-nowrap`}>
                    <HealthBadge health={h} />
                  </td>
                  <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                    <span className="text-blue-600 dark:text-blue-400 font-semibold">
                      {h?.inflight ?? 0}
                    </span>{' '}
                    / {h?.total_requests ?? 0}
                  </td>
                  <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                    <span
                      className={
                        (h?.total_errors ?? 0) > 0
                          ? 'text-red-600 dark:text-red-400 font-medium'
                          : 'text-ink-muted'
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
      </table>
    </div>
  );
}
