import { memo, useId, useMemo } from 'react';
import { ArrowRight, HardDrive } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { OverviewResp } from '../../../types/dashboard';
import type { DriveRecord } from '../../../types/drives';
import { formatNodeScale } from '../../../utils/format';

export interface DriveChannelsWidgetProps {
  variant: string;
  drives: DriveRecord[];
  watchAlerts: OverviewResp['watch_alerts'];
  onNavigate: (tab: ModuleTabKey) => void;
}

const MONO_LADDER_CLASSES = [
  'bg-emerald-600 dark:bg-emerald-400',
  'bg-zinc-700 dark:bg-zinc-300',
  'bg-zinc-500 dark:bg-zinc-500',
  'bg-zinc-400 dark:bg-zinc-600',
  'bg-zinc-300 dark:bg-zinc-700',
] as const;

function getDriveWatchStatus(
  drive: DriveRecord,
  alertMap: Map<string, string>
): { label: string; dotClassName: string } {
  const alertStatus = alertMap.get(drive.drive_id);
  if (
    alertStatus === 'expired' ||
    alertStatus === 'renewal_failed' ||
    alertStatus === 'non_https_skipped'
  ) {
    return { label: '通道异常', dotClassName: 'bg-surface-danger-solid' };
  }
  if (alertStatus === 'expiring_soon') {
    return { label: '即将到期', dotClassName: 'bg-surface-warning-solid' };
  }
  if (drive.watch_channel_id) {
    return { label: 'Push 在线', dotClassName: 'bg-surface-success-solid' };
  }
  return { label: '轮询模式', dotClassName: 'bg-ink-subtle' };
}

export const DriveChannelsWidget = memo(function DriveChannelsWidget({
  variant,
  drives,
  watchAlerts,
  onNavigate,
}: DriveChannelsWidgetProps) {
  const headingId = useId();
  const safeDrives = useMemo(() => (Array.isArray(drives) ? drives : []), [drives]);

  const alertMap = useMemo(() => {
    const map = new Map<string, string>();
    if (Array.isArray(watchAlerts)) {
      for (const alert of watchAlerts) {
        if (alert?.drive_id) {
          map.set(alert.drive_id, alert.status);
        }
      }
    }
    return map;
  }, [watchAlerts]);

  const sortedDrives = useMemo(
    () => [...safeDrives].sort((a, b) => (b.total_nodes || 0) - (a.total_nodes || 0)),
    [safeDrives]
  );

  const totalNodes = useMemo(
    () => sortedDrives.reduce((sum, item) => sum + Math.max(0, item.total_nodes || 0), 0),
    [sortedDrives]
  );

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary truncate">
            云盘通道与索引
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
            {sortedDrives.length}
          </span>
        </div>
        <button
          type="button"
          onClick={() => onNavigate('drives')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>管理网盘</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      {sortedDrives.length === 0 ? (
        <div className="flex-1 px-4 py-8 flex flex-col items-center justify-center text-center gap-1.5">
          <HardDrive className="h-4 w-4 text-ink-muted" aria-hidden="true" />
          <div className="text-[12.5px] font-medium text-ink-primary">暂未接入云盘</div>
          <div className="text-[11.5px] text-ink-muted">
            前往网盘管理添加 Google Drive 或 OpenList
          </div>
        </div>
      ) : variant === 'chips' ? (
        <div className="p-3.5 grid grid-cols-1 sm:grid-cols-2 gap-2 flex-1 content-start">
          {sortedDrives.slice(0, 6).map((drive) => {
            const watch = getDriveWatchStatus(drive, alertMap);
            return (
              <button
                key={drive.drive_id}
                type="button"
                onClick={() => onNavigate('drives')}
                className="rounded-xl border border-border-subtle bg-surface-subtle/50 hover:bg-surface-subtle hover:border-border-strong px-3 py-2.5 text-left transition-colors"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-medium text-ink-primary truncate">
                    {drive.drive_name || drive.drive_id}
                  </span>
                  <span
                    aria-hidden="true"
                    className={`h-1.5 w-1.5 rounded-full shrink-0 ${watch.dotClassName}`}
                  />
                </div>
                <div className="mt-1 flex items-center justify-between gap-2 text-[11px] text-ink-muted tabular-nums">
                  <span>{watch.label}</span>
                  <span className="tabular-nums">{formatNodeScale(drive.total_nodes)} 节点</span>
                </div>
              </button>
            );
          })}
        </div>
      ) : (
        <div className="p-4 flex-1 flex flex-col gap-3.5">
          <div>
            <div className="flex items-baseline justify-between gap-2 text-xs">
              <span className="text-ink-muted">总索引节点分布</span>
              <span className="font-mono font-semibold text-ink-primary tabular-nums">
                {totalNodes.toLocaleString()}
              </span>
            </div>
            <div
              role="img"
              aria-label={`共 ${sortedDrives.length} 个云盘，总计 ${totalNodes.toLocaleString()} 个索引节点`}
              className="mt-2 h-2 w-full rounded-full bg-surface-subtle overflow-hidden flex gap-[2px]"
            >
              {sortedDrives.slice(0, 5).map((drive, idx) => {
                const ratio =
                  totalNodes > 0
                    ? Math.max(4, Math.round((drive.total_nodes / totalNodes) * 100))
                    : 20;
                return (
                  <span
                    key={drive.drive_id}
                    className={`h-full first:rounded-l-full last:rounded-r-full ${
                      MONO_LADDER_CLASSES[idx % MONO_LADDER_CLASSES.length]
                    }`}
                    style={{ width: `${ratio}%` }}
                  />
                );
              })}
            </div>
          </div>

          <ul className="space-y-2 flex-1">
            {sortedDrives.slice(0, 5).map((drive, idx) => {
              const watch = getDriveWatchStatus(drive, alertMap);
              return (
                <li key={drive.drive_id}>
                  <button
                    type="button"
                    onClick={() => onNavigate('drives')}
                    className="w-full flex items-center justify-between gap-2 rounded-lg px-1.5 py-1 -mx-1.5 hover:bg-surface-subtle/70 text-left transition-colors"
                  >
                    <span className="min-w-0 flex items-center gap-2">
                      <span
                        aria-hidden="true"
                        className={`h-2 w-2 rounded-[2px] shrink-0 ${
                          MONO_LADDER_CLASSES[idx % MONO_LADDER_CLASSES.length]
                        }`}
                      />
                      <span className="text-xs font-medium text-ink-primary truncate">
                        {drive.drive_name || drive.drive_id}
                      </span>
                    </span>
                    <span className="shrink-0 flex items-center gap-2 text-[11px] text-ink-muted tabular-nums">
                      <span className="inline-flex items-center gap-1">
                        <span
                          aria-hidden="true"
                          className={`h-1.5 w-1.5 rounded-full ${watch.dotClassName}`}
                        />
                        <span>{watch.label}</span>
                      </span>
                      <span className="tabular-nums text-ink-secondary">
                        {formatNodeScale(drive.total_nodes)}
                      </span>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </section>
  );
});
