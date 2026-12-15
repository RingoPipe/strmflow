import { memo } from 'react';
import { Play, RefreshCw, Server, Tv } from 'lucide-react';
import type { ModuleTabKey, OverviewResp } from '../../types';
import { StatusDot, btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';

interface DashboardHeaderBarProps {
  overview: OverviewResp | null;
  busy: string;
  loadingMedia: boolean;
  onSyncAllIncremental: () => void;
  onRcloneFullRefresh: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
  onManualRefresh: () => void;
}

export const DashboardHeaderBar = memo(function DashboardHeaderBar({
  overview,
  busy,
  loadingMedia,
  onSyncAllIncremental,
  onRcloneFullRefresh,
  onNavigate,
  onManualRefresh,
}: DashboardHeaderBarProps) {
  return (
    <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-3">
      <div className="w-full sm:w-auto overflow-x-auto">
        <div className="inline-flex sm:flex sm:flex-wrap items-center gap-2 sm:gap-3 whitespace-nowrap sm:whitespace-normal text-xs text-ink-muted tabular-nums py-0.5">
          <StatusDot on={true} pulse label={`运行 ${overview?.uptime_display || '-'}`} />
          <span aria-hidden="true" className="text-ink-subtle">
            |
          </span>
          <span>
            已索引{' '}
            <b className="font-mono text-slate-800 dark:text-zinc-200">
              {(overview?.total_indexed_nodes ?? 0).toLocaleString()}
            </b>{' '}
            网盘节点
          </span>
          <span aria-hidden="true" className="text-ink-subtle">
            |
          </span>
          <span>
            GD Push 通道{' '}
            <b className="font-mono text-emerald-700 dark:text-emerald-400">
              {overview?.active_watches ?? 0}
            </b>{' '}
            在线
          </span>
        </div>
      </div>

      <div className="w-full sm:w-auto flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2">
        <button
          type="button"
          disabled={busy !== ''}
          onClick={onSyncAllIncremental}
          className={`${btnPrimaryCls} w-full sm:w-auto`}
        >
          <Play className="h-3.5 w-3.5" /> 全盘增量同步
        </button>
        <div className="grid grid-cols-[minmax(0,1.25fr)_minmax(0,1.1fr)_minmax(0,0.85fr)] sm:contents gap-2">
          <button
            type="button"
            disabled={busy !== ''}
            onClick={onRcloneFullRefresh}
            className={`${btnSecondaryCls} px-2 sm:px-3.5 text-xs sm:text-[13px]`}
          >
            <Server className="h-3.5 w-3.5 shrink-0" />{' '}
            <span className="truncate">刷新 Rclone</span>
          </button>
          <button
            type="button"
            onClick={() => onNavigate('emby')}
            className={`${btnSecondaryCls} px-2 sm:px-3.5 text-xs sm:text-[13px]`}
          >
            <Tv className="h-3.5 w-3.5 shrink-0" /> <span className="truncate">Emby 刷库</span>
          </button>
          <button
            type="button"
            onClick={onManualRefresh}
            className={`${btnSecondaryCls} px-2 sm:px-3.5 text-xs sm:text-[13px]`}
          >
            <RefreshCw className={`h-3.5 w-3.5 shrink-0 ${loadingMedia ? 'animate-spin' : ''}`} />{' '}
            <span className="truncate">刷新</span>
          </button>
        </div>
      </div>
    </div>
  );
});
