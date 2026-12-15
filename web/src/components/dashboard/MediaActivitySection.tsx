import { memo, useState } from 'react';
import type { ReactNode } from 'react';
import {
  ArrowRight,
  ExternalLink,
  Film,
  FolderMinus,
  FolderPlus,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import type { DashboardMediaResp, MediaActivityRecord, ModuleTabKey } from '../../types';
import { formatShortTime } from '../../utils/format';
import { Panel, Skeleton } from '../UiPrimitives';
import { formatDashboardBytes } from './dashboardHelpers';

function PosterThumb({
  url,
  title,
  tone,
}: {
  url?: string | null;
  title: string;
  tone: 'add' | 'del' | 'warn';
}) {
  const [failed, setFailed] = useState(false);
  const src = url || undefined;
  if (src && !failed) {
    return (
      <img
        src={src}
        alt={title}
        loading="lazy"
        onError={() => setFailed(true)}
        className="h-14 w-10 rounded-md object-cover border border-slate-200 dark:border-zinc-700 shrink-0 bg-slate-100 dark:bg-zinc-800"
      />
    );
  }
  const palette =
    tone === 'add'
      ? // eslint-disable-next-line strmflow-tokens/no-low-contrast-status-text -- decorative icon-only poster fallback tile
        'bg-emerald-50 dark:bg-emerald-950/50 text-emerald-600 dark:text-emerald-400 border-emerald-200/70 dark:border-emerald-900'
      : tone === 'warn'
        ? // eslint-disable-next-line strmflow-tokens/no-low-contrast-status-text -- decorative icon-only poster fallback tile
          'bg-amber-50 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 border-amber-200/70 dark:border-amber-900'
        : 'bg-rose-50 dark:bg-rose-950/50 text-rose-600 dark:text-rose-400 border-rose-200/70 dark:border-rose-900';
  return (
    <div
      className={`h-14 w-10 rounded-md border flex items-center justify-center shrink-0 ${palette}`}
    >
      {tone === 'add' ? (
        <Film className="h-4 w-4" />
      ) : tone === 'warn' ? (
        <ShieldCheck className="h-4 w-4" />
      ) : (
        <Trash2 className="h-4 w-4" />
      )}
    </div>
  );
}

function ActivityRow({ rec, kind }: { rec: MediaActivityRecord; kind: 'added' | 'deleted' }) {
  const isFolderDel = rec.action === 'folder_deleted';
  const isSpared = rec.action === 'spared';
  const isWash = rec.action === 'updated';
  const tone: 'add' | 'del' | 'warn' = kind === 'added' ? 'add' : isSpared ? 'warn' : 'del';

  return (
    <div className="group flex items-center gap-3.5 px-5 py-3 hover:bg-slate-50/90 dark:hover:bg-zinc-800/45 transition-colors duration-150">
      <PosterThumb url={rec.poster_url} title={rec.media_title} tone={tone} />
      <div className="min-w-0 flex-1 space-y-1">
        <div className="flex items-center gap-2 min-w-0">
          {rec.emby_web_url ? (
            <a
              href={rec.emby_web_url}
              target="_blank"
              rel="noreferrer"
              className="font-semibold text-[13.5px] text-slate-900 dark:text-zinc-100 hover:text-blue-600 dark:hover:text-blue-400 truncate inline-flex items-center gap-1"
            >
              <span className="truncate">{rec.media_title || rec.file_name}</span>
              <ExternalLink className="h-3 w-3 shrink-0 opacity-60" />
            </a>
          ) : (
            <span className="font-semibold text-[13.5px] text-slate-900 dark:text-zinc-100 truncate">
              {rec.media_title || rec.file_name}
            </span>
          )}
          {rec.episode_label && (
            <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 font-mono text-[11px] font-medium text-slate-600 dark:text-zinc-300 shrink-0">
              {rec.episode_label}
            </span>
          )}
          {kind === 'added' ? (
            <span
              className={`rounded px-1.5 py-0.5 text-[11px] font-medium shrink-0 ${
                isWash
                  ? 'bg-surface-info text-ink-info'
                  : 'bg-emerald-50 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400'
              }`}
            >
              {isWash ? '洗版更新' : '新增入库'}
            </span>
          ) : (
            <span
              className={`rounded px-1.5 py-0.5 text-[11px] font-medium shrink-0 ${
                isSpared
                  ? 'bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300'
                  : 'bg-rose-50 dark:bg-rose-950/60 text-rose-700 dark:text-rose-400'
              }`}
            >
              {isSpared ? '同名保护' : isFolderDel ? '整目录合并移除' : '单集移除'}
            </span>
          )}
          {rec.meta_gc_count > 0 && (
            <span className="rounded bg-violet-50 dark:bg-violet-950/60 px-1.5 py-0.5 font-mono text-[11px] text-violet-600 dark:text-violet-400 shrink-0">
              GC {rec.meta_gc_count}
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-muted">
          <span className="truncate font-mono text-[11.5px] max-w-[72%]" title={rec.rel_path}>
            {rec.file_name || rec.rel_path}
          </span>
          <span className="shrink-0 flex items-center gap-2 text-[11.5px] text-ink-muted">
            {rec.file_size > 0 && (
              <span className="font-mono">{formatDashboardBytes(rec.file_size)}</span>
            )}
            <span>{rec.task_name}</span>
            <span className="font-mono">{formatShortTime(rec.created_at)}</span>
          </span>
        </div>
      </div>
    </div>
  );
}

interface ActivityFeedPanelProps {
  icon: ReactNode;
  title: string;
  badgeClassName: string;
  actionLabel: string;
  emptyLabel: string;
  kind: 'added' | 'deleted';
  records: MediaActivityRecord[] | undefined;
  isLoading: boolean;
  onNavigateRecords: () => void;
}

function ActivityFeedPanel({
  icon,
  title,
  badgeClassName,
  actionLabel,
  emptyLabel,
  kind,
  records,
  isLoading,
  onNavigateRecords,
}: ActivityFeedPanelProps) {
  return (
    <Panel
      title={
        <span className="inline-flex items-center gap-2">
          {icon}
          <span>{title}</span>
          <span className={badgeClassName}>{records?.length ?? 0}</span>
        </span>
      }
      noPad
      right={
        <button
          type="button"
          onClick={onNavigateRecords}
          className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 text-xs font-medium text-ink-info hover:underline"
        >
          <span>{actionLabel}</span>
          <ArrowRight className="h-3.5 w-3.5" />
        </button>
      }
    >
      <div className="divide-y divide-slate-100 dark:divide-zinc-800/80 max-h-[420px] overflow-y-auto">
        {isLoading ? (
          <div className="p-5 space-y-3">
            {[0, 1, 2].map((idx) => (
              <div key={idx} className="flex items-center gap-3.5">
                <Skeleton className="h-14 w-10 rounded-md shrink-0" />
                <div className="flex-1 space-y-2">
                  <Skeleton className="h-3.5 w-2/3" />
                  <Skeleton className="h-3 w-1/2" />
                </div>
              </div>
            ))}
          </div>
        ) : !records?.length ? (
          <div className="py-12 text-center text-sm text-ink-muted">{emptyLabel}</div>
        ) : (
          records.slice(0, 10).map((rec) => <ActivityRow key={rec.id} rec={rec} kind={kind} />)
        )}
      </div>
    </Panel>
  );
}

interface MediaActivitySectionProps {
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const MediaActivitySection = memo(function MediaActivitySection({
  mediaData,
  loadingMedia,
  onNavigate,
}: MediaActivitySectionProps) {
  const isInitialLoading = loadingMedia && !mediaData;
  const navigateRecords = () => onNavigate('records');

  return (
    <div className="grid grid-cols-1 lg:grid-cols-2 gap-5 items-start">
      <ActivityFeedPanel
        icon={<FolderPlus className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />}
        title="最近新增与洗版"
        badgeClassName="rounded-full bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 font-mono text-[11px] font-medium text-emerald-700 dark:text-emerald-400"
        actionLabel="同步记录"
        emptyLabel="暂无新增入库动态"
        kind="added"
        records={mediaData?.recent_added}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />

      <ActivityFeedPanel
        icon={<FolderMinus className="h-4 w-4 text-rose-600 dark:text-rose-400" />}
        title="最近删除与清理"
        badgeClassName="rounded-full bg-rose-50 dark:bg-rose-950/60 px-2 py-0.5 font-mono text-[11px] font-medium text-rose-700 dark:text-rose-400"
        actionLabel="全部记录"
        emptyLabel="暂无删除与回收记录"
        kind="deleted"
        records={mediaData?.recent_deleted}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />
    </div>
  );
});
