import { memo } from 'react';
import { HardDrive } from 'lucide-react';
import type {
  AppConfig,
  DashboardMediaResp,
  DriveRecord,
  ModuleTabKey,
  OverviewResp,
  SyncTask,
} from '../../types';
import { useIsMobile } from '../../hooks/useMediaQuery';
import { ScrollableTable, StatusDot, btnGhostCls, tableTdCls, tableThCls } from '../UiPrimitives';
import { resolveTaskPaths } from './dashboardHelpers';

interface ServiceHealthTasksPanelProps {
  overview: OverviewResp | null;
  config: AppConfig;
  mediaData: DashboardMediaResp | null;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onNavigate: (tab: ModuleTabKey) => void;
}

export const ServiceHealthTasksPanel = memo(function ServiceHealthTasksPanel({
  overview,
  config,
  mediaData,
  drives,
  tasks,
  onNavigate,
}: ServiceHealthTasksPanelProps) {
  const isMobile = useIsMobile();
  return (
    <section className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <h2 className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink-primary">
            同步任务与服务健康状态
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] font-normal text-ink-secondary tabular-nums">
            {tasks.length}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => onNavigate('accounts')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md bg-surface-card border border-border-default px-2.5 py-1 hover:border-border-strong transition-colors"
          >
            <StatusDot
              on={(overview?.total_accounts ?? 0) > 0}
              label={`Google ${overview?.total_accounts ?? 0}`}
              statusText={(overview?.total_accounts ?? 0) > 0 ? '已配置' : '未配置'}
            />
          </button>
          <button
            type="button"
            onClick={() => onNavigate('storage')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md bg-surface-card border border-border-default px-2.5 py-1 hover:border-border-strong transition-colors"
          >
            <StatusDot
              on={config.mount_checks.some((m) => m.enabled)}
              label={`哨兵 ${config.mount_checks.filter((m) => m.enabled).length}`}
              statusText={config.mount_checks.some((m) => m.enabled) ? '已启用' : '未启用'}
            />
          </button>
          <button
            type="button"
            onClick={() => onNavigate('storage')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md bg-surface-card border border-border-default px-2.5 py-1 hover:border-border-strong transition-colors"
          >
            <StatusDot
              on={config.rclone_targets.some((r) => r.enabled)}
              label={`Rclone ${config.rclone_targets.filter((r) => r.enabled).length}`}
              statusText={config.rclone_targets.some((r) => r.enabled) ? '已启用' : '未启用'}
            />
          </button>
          <button
            type="button"
            onClick={() => onNavigate('emby')}
            className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md bg-surface-card border border-border-default px-2.5 py-1 hover:border-border-strong transition-colors"
          >
            <StatusDot
              on={!!mediaData?.emby_connected}
              label={`Emby ${config.emby_servers.filter((e) => e.enabled).length}`}
              statusText={mediaData?.emby_connected ? '在线' : '未连接'}
            />
          </button>
          <button type="button" onClick={() => onNavigate('logs')} className={btnGhostCls}>
            <HardDrive className="h-3.5 w-3.5" aria-hidden="true" /> 运行日志
          </button>
        </div>
      </div>

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        {isMobile ? (
          tasks.length === 0 ? (
            <div className="py-8 text-center text-sm text-ink-muted">暂未配置同步任务</div>
          ) : (
            <div className="divide-y divide-border-subtle">
              {tasks.map((t) => {
                const drv = drives.find((d) => d.drive_id === t.drive_id);
                const { srcPath, dstPath } = resolveTaskPaths(t);
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => onNavigate('tasks')}
                    className="w-full text-left p-3.5 space-y-1.5 hover:bg-surface-subtle/50 active:bg-surface-subtle transition-colors"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <StatusDot
                        on={t.enabled}
                        label={t.name}
                        statusText={t.enabled ? '已启用' : '已停用'}
                      />
                      <span className="shrink-0 rounded-md bg-surface-badge border border-border-badge px-2 py-0.5 font-mono text-[11px] font-medium text-ink-badge uppercase">
                        {t.strm_mode === 'local' ? 'LOCAL' : t.cloud_link_type}
                      </span>
                    </div>
                    <div className="text-xs font-mono text-ink-muted break-all">
                      {srcPath} → {dstPath}
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-ink-muted tabular-nums">
                      <span>
                        {drv
                          ? `${drv.drive_name} · ${drv.total_nodes.toLocaleString()}`
                          : t.drive_id}
                      </span>
                      <span className="truncate max-w-full">{t.last_status || '就绪'}</span>
                    </div>
                  </button>
                );
              })}
            </div>
          )
        ) : (
          <ScrollableTable label="同步任务与服务健康状态列表">
            <thead>
              <tr>
                <th scope="col" className={tableThCls}>
                  任务名称
                </th>
                <th scope="col" className={tableThCls}>
                  模式
                </th>
                <th scope="col" className={tableThCls}>
                  网盘目录 → 本地输出
                </th>
                <th scope="col" className={tableThCls}>
                  源网盘 / 节点
                </th>
                <th scope="col" className={tableThCls}>
                  最近状态
                </th>
              </tr>
            </thead>
            <tbody>
              {tasks.length === 0 ? (
                <tr>
                  <td colSpan={5} className="py-8 text-center text-sm text-ink-muted">
                    暂未配置同步任务
                  </td>
                </tr>
              ) : (
                tasks.map((t) => {
                  const drv = drives.find((d) => d.drive_id === t.drive_id);
                  const { srcPath, dstPath } = resolveTaskPaths(t);
                  return (
                    <tr
                      key={t.id}
                      onClick={() => onNavigate('tasks')}
                      className="cursor-pointer hover:bg-surface-subtle/60 transition-colors duration-100"
                    >
                      <td className={`${tableTdCls} font-medium whitespace-nowrap`}>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            onNavigate('tasks');
                          }}
                          className="inline-flex items-center gap-2 text-left font-medium text-ink-primary hover:underline rounded transition-colors"
                        >
                          <StatusDot
                            on={t.enabled}
                            label={t.name}
                            statusText={t.enabled ? '已启用' : '已停用'}
                          />
                        </button>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <span className="rounded-md bg-surface-badge border border-border-badge px-2 py-0.5 font-mono text-[11.5px] font-medium text-ink-badge uppercase">
                          {t.strm_mode === 'local' ? 'LOCAL 挂载' : t.cloud_link_type}
                        </span>
                      </td>
                      <td className={`${tableTdCls} text-xs text-ink-muted`}>
                        {srcPath} → {dstPath}
                      </td>
                      <td className={`${tableTdCls} text-xs text-ink-muted whitespace-nowrap`}>
                        {drv
                          ? `${drv.drive_name} · ${drv.total_nodes.toLocaleString()}`
                          : t.drive_id}
                      </td>
                      <td className={`${tableTdCls} text-xs text-ink-muted whitespace-nowrap`}>
                        {t.last_status || '就绪'}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </ScrollableTable>
        )}
      </div>
    </section>
  );
});
