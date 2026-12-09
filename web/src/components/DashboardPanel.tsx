import { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowRight,
  ExternalLink,
  Film,
  FolderMinus,
  FolderPlus,
  FolderSync,
  HardDrive,
  Play,
  Radio,
  RefreshCw,
  Server,
  ShieldCheck,
  Sparkles,
  Star,
  Trash2,
  Tv,
} from 'lucide-react';
import type {
  AppConfig,
  DashboardMediaResp,
  DriveRecord,
  MediaActivityRecord,
  ModuleTabKey,
  OverviewResp,
  SyncTask,
} from '../types';
import { api, isAbortError } from '../api';
import { useVisibilityPolling } from '../hooks/useVisibilityPolling';
import { useOverview } from '../stores/overviewStore';
import { getErrorMessage } from '../utils/error';
import {
  Panel,
  Skeleton,
  StatusDot,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  tableTdCls,
  tableThCls,
} from './UiPrimitives';

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let n = bytes;
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${n >= 100 ? n.toFixed(0) : n.toFixed(1)} ${units[i]}`;
}

function formatShortTime(ts: string): string {
  try {
    const d = new Date(ts);
    const now = Date.now();
    const diffSec = Math.max(0, Math.floor((now - d.getTime()) / 1000));
    if (diffSec < 60) return '刚刚';
    if (diffSec < 3600) return `${Math.floor(diffSec / 60)} 分钟前`;
    if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} 小时前`;
    return `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(
      d.getHours(),
    ).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  } catch {
    return ts;
  }
}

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
      ? 'bg-emerald-50 dark:bg-emerald-950/50 text-emerald-600 dark:text-emerald-400 border-emerald-200/70 dark:border-emerald-900'
      : tone === 'warn'
      ? 'bg-amber-50 dark:bg-amber-950/50 text-amber-600 dark:text-amber-400 border-amber-200/70 dark:border-amber-900'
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

function ActivityRow({
  rec,
  kind,
}: {
  rec: MediaActivityRecord;
  kind: 'added' | 'deleted';
}) {
  const isFolderDel = rec.action === 'folder_deleted';
  const isSpared = rec.action === 'spared';
  const isWash = rec.action === 'updated';
  const tone: 'add' | 'del' | 'warn' =
    kind === 'added' ? 'add' : isSpared ? 'warn' : 'del';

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
                  ? 'bg-blue-50 dark:bg-blue-950/60 text-blue-600 dark:text-blue-400'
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
              {isSpared ? '同名保护' : isFolderDel ? '整剧 O(1) 移除' : '单集移除'}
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
            {rec.file_size > 0 && <span className="font-mono">{formatBytes(rec.file_size)}</span>}
            <span>{rec.task_name}</span>
            <span className="font-mono">{formatShortTime(rec.created_at)}</span>
          </span>
        </div>
      </div>
    </div>
  );
}

export function DashboardPanel({
  overview: overviewProp,
  config,
  drives,
  tasks,
  onNavigate,
  onRefreshAll,
  onUnauthorized,
  notify,
}: {
  overview?: OverviewResp | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  onNavigate: (tab: ModuleTabKey) => void;
  onRefreshAll: () => Promise<void>;
  onUnauthorized?: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const storeOverview = useOverview();
  const overview = overviewProp !== undefined ? overviewProp : storeOverview;
  const [busy, setBusy] = useState('');
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(null);
  const [loadingMedia, setLoadingMedia] = useState(true);
  const [selectedLib, setSelectedLib] = useState<string>('ALL');
  const [wallExpanded, setWallExpanded] = useState(false);
  const [posterErrIds, setPosterErrIds] = useState<Record<string, boolean>>({});
  const postSyncTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (postSyncTimerRef.current !== null) {
        clearTimeout(postSyncTimerRef.current);
        postSyncTimerRef.current = null;
      }
    };
  }, []);

  const loadMedia = useCallback(
    async (signal: AbortSignal) => {
      try {
        setLoadingMedia(true);
        const data = await api.getDashboardMedia({ signal });
        if (!signal.aborted) {
          setMediaData(data);
        }
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        if ((e as { message?: string })?.message === 'UNAUTHORIZED') {
          onUnauthorized?.();
        }
        // keep previous snapshot on transient failure
      } finally {
        if (!signal.aborted) {
          setLoadingMedia(false);
        }
      }
    },
    [onUnauthorized]
  );

  const { trigger: triggerMediaPoll } = useVisibilityPolling({
    intervalMs: 30000,
    immediate: true,
    onPoll: loadMedia,
  });

  const runQuick = async (key: string, fn: () => Promise<void>) => {
    setBusy(key);
    try {
      await fn();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setBusy('');
    }
  };

  const totalSeries =
    mediaData?.emby_summaries.reduce((acc, s) => acc + s.series_count, 0) ?? 0;
  const totalEpisodes =
    mediaData?.emby_summaries.reduce((acc, s) => acc + s.episode_count, 0) ?? 0;
  const totalMovies =
    mediaData?.emby_summaries.reduce((acc, s) => acc + s.movie_count, 0) ?? 0;

  const allLibraries = Array.from(
    new Map(
      (mediaData?.emby_summaries ?? [])
        .flatMap((s) => s.libraries)
        .filter((l) => l.name)
        .map((l) => [l.name, l.name]),
    ).values(),
  );

  const visibleWall = (mediaData?.latest_items ?? []).filter(
    (it) => selectedLib === 'ALL' || it.library_name === selectedLib,
  );

  const activeIntegrations =
    config.emby_servers.filter((s) => s.enabled).length +
    config.rclone_targets.filter((r) => r.enabled).length +
    config.alist_targets.filter((a) => a.enabled).length +
    config.outbound_webhooks.filter((w) => w.enabled).length;

  return (
    <div className="space-y-6">
      {/* 顶部控制条 + 4 张宽松指标卡 */}
      <div className="space-y-4">
        <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-3">
          <div className="w-full sm:w-auto overflow-x-auto">
            <div className="inline-flex sm:flex sm:flex-wrap items-center gap-2 sm:gap-3 whitespace-nowrap sm:whitespace-normal text-xs text-ink-muted tabular-nums py-0.5">
              <StatusDot on={true} pulse label={`运行 ${overview?.uptime_display || '-'}`} />
              <span aria-hidden="true" className="text-ink-subtle">|</span>
              <span>
                已索引{' '}
                <b className="font-mono text-slate-800 dark:text-zinc-200">
                  {(overview?.total_indexed_nodes ?? 0).toLocaleString()}
                </b>{' '}
                网盘节点
              </span>
              <span aria-hidden="true" className="text-ink-subtle">|</span>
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
              onClick={() =>
                runQuick('inc', async () => {
                  const res = await api.actionSyncAllIncremental();
                  notify('success', res.message);
                  if (postSyncTimerRef.current !== null) {
                    clearTimeout(postSyncTimerRef.current);
                  }
                  postSyncTimerRef.current = setTimeout(() => {
                    postSyncTimerRef.current = null;
                    void onRefreshAll();
                    triggerMediaPoll();
                  }, 1000);
                })
              }
              className={`${btnPrimaryCls} w-full sm:w-auto`}
            >
              <Play className="h-3.5 w-3.5" /> 全盘增量同步
            </button>
            <div className="grid grid-cols-[minmax(0,1.25fr)_minmax(0,1.1fr)_minmax(0,0.85fr)] sm:contents gap-2">
              <button
                type="button"
                disabled={busy !== ''}
                onClick={() =>
                  runQuick('rc', async () => {
                    const res = await api.actionRcloneFullRefresh();
                    notify('success', res.results.join(' | '));
                  })
                }
                className={`${btnSecondaryCls} px-2 sm:px-3.5 text-xs sm:text-[13px]`}
              >
                <Server className="h-3.5 w-3.5 shrink-0" /> <span className="truncate">刷新 Rclone</span>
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
                onClick={() => {
                  void onRefreshAll();
                  triggerMediaPoll();
                }}
                className={`${btnSecondaryCls} px-2 sm:px-3.5 text-xs sm:text-[13px]`}
              >
                <RefreshCw className={`h-3.5 w-3.5 shrink-0 ${loadingMedia ? 'animate-spin' : ''}`} />{' '}
                <span className="truncate">刷新</span>
              </button>
            </div>
          </div>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
          <button
            type="button"
            onClick={() => onNavigate('emby')}
            className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-blue-400/75 dark:hover:border-blue-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-200"
          >
            <div className="flex items-center justify-between">
              <span className="text-[13px] font-medium text-ink-muted">
                Emby 媒体库规模
              </span>
              <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-blue-50 dark:bg-blue-950/50 text-blue-600 dark:text-blue-400 ring-1 ring-inset ring-blue-500/15 transition-transform duration-200 group-hover:scale-105">
                <Tv className="h-4 w-4" />
              </span>
            </div>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-zinc-50">
                {mediaData?.emby_connected ? totalEpisodes.toLocaleString() : '-'}
              </span>
              <span className="text-xs text-ink-muted">集</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted">
              {mediaData?.emby_connected
                ? `剧集 ${totalSeries} 部 · 电影 ${totalMovies} 部`
                : '暂未接入 Emby 服务器'}
            </div>
          </button>

          <button
            type="button"
            onClick={() => onNavigate('records')}
            className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-emerald-400/75 dark:hover:border-emerald-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-200"
          >
            <div className="flex items-center justify-between">
              <span className="text-[13px] font-medium text-ink-muted">
                今日媒体变更
              </span>
              <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-400 ring-1 ring-inset ring-emerald-500/15 transition-transform duration-200 group-hover:scale-105">
                <Sparkles className="h-4 w-4" />
              </span>
            </div>
            <div className="mt-3 flex items-baseline gap-3 font-mono text-2xl font-bold tracking-tight tabular-nums">
              <span className="text-emerald-700 dark:text-emerald-400">
                +{mediaData?.today_added_count ?? 0}
              </span>
              <span aria-hidden="true" className="text-ink-subtle text-lg">/</span>
              <span className="text-rose-600 dark:text-rose-400">
                -{mediaData?.today_deleted_count ?? 0}
              </span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              近期待查：新增 {mediaData?.recent_added.length ?? 0} · 删除{' '}
              {mediaData?.recent_deleted.length ?? 0}
            </div>
          </button>

          <button
            type="button"
            onClick={() => onNavigate('drives')}
            className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-amber-400/75 dark:hover:border-amber-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-200"
          >
            <div className="flex items-center justify-between">
              <span className="text-[13px] font-medium text-ink-muted">
                实时推送与网盘
              </span>
              <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-amber-50 dark:bg-amber-950/50 text-amber-700 dark:text-amber-400 ring-1 ring-inset ring-amber-500/15 transition-transform duration-200 group-hover:scale-105">
                <Radio className="h-4 w-4" />
              </span>
            </div>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-zinc-50">
                {overview?.active_watches ?? 0} / {overview?.total_drives ?? 0}
              </span>
              <span className="text-xs text-ink-muted">Push 在线</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              授权账号 {overview?.total_accounts ?? 0} · 防抖 {config.server.debounce_seconds}s
            </div>
          </button>

          <button
            type="button"
            onClick={() => onNavigate('tasks')}
            className="group text-left cursor-pointer rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card hover:border-violet-400/75 dark:hover:border-violet-500/60 hover:shadow-card-hover hover:-translate-y-0.5 active:translate-y-0 p-5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-200"
          >
            <div className="flex items-center justify-between">
              <span className="text-[13px] font-medium text-ink-muted">
                同步任务与联动
              </span>
              <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-violet-50 dark:bg-violet-950/50 text-violet-600 dark:text-violet-400 ring-1 ring-inset ring-violet-500/15 transition-transform duration-200 group-hover:scale-105">
                <FolderSync className="h-4 w-4" />
              </span>
            </div>
            <div className="mt-3 flex items-baseline gap-2 tabular-nums">
              <span className="text-2xl font-bold font-mono tracking-tight text-slate-900 dark:text-zinc-50">
                {overview?.enabled_tasks ?? 0} / {overview?.total_tasks ?? 0}
              </span>
              <span className="text-xs text-ink-muted">任务启用</span>
            </div>
            <div className="mt-2 text-xs text-ink-muted tabular-nums">
              联动组件 {activeIntegrations} 项（Emby {config.emby_servers.length} · Rclone{' '}
              {config.rclone_targets.length}）
            </div>
          </button>
        </div>
      </div>

      {/* Emby 媒体库海报墙（全宽 2:3 竖版海报，内网安全代理） */}
      <Panel
        title={
          <span className="inline-flex items-center gap-2">
            <Film className="h-4 w-4 text-blue-600 dark:text-blue-400" />
            <span>媒体库海报墙（最新入库）</span>
            {mediaData?.emby_connected && (
              <span className="rounded-full bg-surface-badge border border-border-badge/70 px-2 py-0.5 font-mono text-[11px] font-normal text-ink-badge">
                {visibleWall.length}
              </span>
            )}
          </span>
        }
        right={
          <div className="flex flex-wrap items-center gap-1.5">
            {allLibraries.length > 1 && (
              <>
                <button
                  type="button"
                  onClick={() => setSelectedLib('ALL')}
                  className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                    selectedLib === 'ALL'
                      ? 'bg-blue-600 text-white'
                      : 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 hover:bg-slate-200 dark:hover:bg-zinc-700'
                  }`}
                >
                  全部
                </button>
                {allLibraries.map((lib) => (
                  <button
                    key={lib}
                    type="button"
                    onClick={() => setSelectedLib(lib)}
                    className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                      selectedLib === lib
                        ? 'bg-blue-600 text-white'
                        : 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 hover:bg-slate-200 dark:hover:bg-zinc-700'
                    }`}
                  >
                    {lib}
                  </button>
                ))}
              </>
            )}
            {visibleWall.length > 8 && (
              <button
                type="button"
                onClick={() => setWallExpanded((v) => !v)}
                className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1 text-xs font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors"
              >
                {wallExpanded ? '收起为单行' : `展开全部 (${visibleWall.length})`}
              </button>
            )}
            {mediaData?.emby_summaries?.[0]?.public_host && (
              <a
                href={mediaData.emby_summaries[0].public_host}
                target="_blank"
                rel="noreferrer"
                className="ml-1 inline-flex items-center gap-1 text-xs font-medium text-blue-600 dark:text-blue-400 hover:underline"
              >
                <span>打开 Emby</span>
                <ExternalLink className="h-3.5 w-3.5" />
              </a>
            )}
          </div>
        }
      >
        {loadingMedia && !mediaData ? (
          <div className="flex gap-3.5 overflow-hidden pb-1.5">
            {[0, 1, 2, 3, 4, 5, 6, 7].map((idx) => (
              <div key={idx} className="w-[116px] shrink-0 space-y-2">
                <Skeleton className="aspect-[2/3] w-full rounded-lg" />
                <Skeleton className="h-3 w-4/5" />
                <Skeleton className="h-2.5 w-1/2" />
              </div>
            ))}
          </div>
        ) : !mediaData?.emby_connected ? (
          <div className="py-8 text-center space-y-2">
            <div className="text-sm text-ink-muted">
              暂未连接到 Emby 媒体服务器
            </div>
            <button type="button" onClick={() => onNavigate('emby')} className={btnSecondaryCls}>
              前往配置 Emby
            </button>
          </div>
        ) : visibleWall.length === 0 ? (
          <div className="py-8 text-center text-sm text-ink-muted">
            该媒体库暂无入库项目
          </div>
        ) : (
          <div
            className={
              wallExpanded
                ? 'grid grid-cols-3 sm:grid-cols-5 md:grid-cols-6 lg:grid-cols-8 xl:grid-cols-10 gap-3.5'
                : 'flex gap-3.5 overflow-x-auto pb-1.5'
            }
          >
            {visibleWall.map((item) => {
              const posterSrc = item.poster_url || undefined;
              const imgBroken = posterErrIds[item.item_id];
              return (
                <a
                  key={`${item.server_id}-${item.item_id}`}
                  href={item.emby_web_url || '#'}
                  target="_blank"
                  rel="noreferrer"
                  className={`group block space-y-1.5 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-2 dark:focus-visible:ring-offset-zinc-900 ${
                    wallExpanded ? 'min-w-0' : 'w-[116px] shrink-0'
                  }`}
                >
                  <div className="relative aspect-[2/3] w-full overflow-hidden rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-100 dark:bg-zinc-800/80 shadow-card group-hover:shadow-card-hover group-hover:border-blue-400/60 dark:group-hover:border-blue-500/50 transition-all duration-200">
                    {posterSrc && !imgBroken ? (
                      <img
                        src={posterSrc}
                        alt={item.name}
                        loading="lazy"
                        onError={() =>
                          setPosterErrIds((prev) => ({ ...prev, [item.item_id]: true }))
                        }
                        className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                      />
                    ) : (
                      <div className="h-full w-full flex flex-col items-center justify-center p-2.5 text-center bg-gradient-to-br from-slate-100 to-slate-200 dark:from-zinc-800 dark:to-zinc-900">
                        <Film className="h-6 w-6 text-ink-muted mb-1.5" />
                        <span className="text-[11px] font-medium text-ink-muted line-clamp-3">
                          {item.name}
                        </span>
                      </div>
                    )}

                    {/* 左上角评分标签 */}
                    {item.rating && item.rating > 0 ? (
                      <span className="absolute top-1 left-1 inline-flex items-center gap-0.5 rounded bg-black/75 backdrop-blur-sm px-1.5 py-0.5 font-mono text-[10px] font-semibold text-amber-300">
                        <Star className="h-2.5 w-2.5 fill-amber-300 text-amber-300" />
                        {item.rating.toFixed(1)}
                      </span>
                    ) : null}

                    {/* 右上角集数标签 */}
                    {item.child_count && item.child_count > 0 ? (
                      <span className="absolute top-1 right-1 rounded bg-blue-600/90 backdrop-blur-sm px-1 py-0.5 font-mono text-[10px] font-medium text-white">
                        {item.child_count}集
                      </span>
                    ) : null}

                    {/* 底部渐变库名 */}
                    {item.library_name && (
                      <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/75 via-black/25 to-transparent px-1.5 pt-4 pb-1">
                        <span className="text-[10px] text-white/90 truncate block">
                          {item.library_name}
                        </span>
                      </div>
                    )}
                  </div>

                  <div className="space-y-0.5 px-0.5">
                    <div
                      className="text-xs font-medium leading-snug text-slate-800 dark:text-zinc-100 truncate group-hover:text-blue-600 dark:group-hover:text-blue-400 transition-colors"
                      title={item.name}
                    >
                      {item.name}
                    </div>
                    <div className="text-[11px] text-ink-muted font-mono flex items-center justify-between">
                      <span>{item.year || '-'}</span>
                      <span>{item.item_type === 'Movie' ? '电影' : '剧集'}</span>
                    </div>
                  </div>
                </a>
              );
            })}
          </div>
        )}
      </Panel>

      {/* 等宽双栏媒体变更动态流（最近新增 vs 最近删除，均宽屏不挤压） */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-5 items-start">
        <Panel
          title={
            <span className="inline-flex items-center gap-2">
              <FolderPlus className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
              <span>最近新增与洗版</span>
              <span className="rounded-full bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 font-mono text-[11px] font-medium text-emerald-700 dark:text-emerald-400">
                {mediaData?.recent_added.length ?? 0}
              </span>
            </span>
          }
          noPad
          right={
            <button
              type="button"
              onClick={() => onNavigate('records')}
              className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 text-xs font-medium text-blue-600 dark:text-blue-400 hover:underline"
            >
              <span>同步记录</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </button>
          }
        >
          <div className="divide-y divide-slate-100 dark:divide-zinc-800/80 max-h-[420px] overflow-y-auto">
            {loadingMedia && !mediaData ? (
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
            ) : !mediaData?.recent_added?.length ? (
              <div className="py-12 text-center text-sm text-ink-muted">
                暂无新增入库动态
              </div>
            ) : (
              mediaData.recent_added.slice(0, 10).map((rec) => (
                <ActivityRow key={rec.id} rec={rec} kind="added" />
              ))
            )}
          </div>
        </Panel>

        <Panel
          title={
            <span className="inline-flex items-center gap-2">
              <FolderMinus className="h-4 w-4 text-rose-600 dark:text-rose-400" />
              <span>最近删除与清理</span>
              <span className="rounded-full bg-rose-50 dark:bg-rose-950/60 px-2 py-0.5 font-mono text-[11px] font-medium text-rose-700 dark:text-rose-400">
                {mediaData?.recent_deleted.length ?? 0}
              </span>
            </span>
          }
          noPad
          right={
            <button
              type="button"
              onClick={() => onNavigate('records')}
              className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 text-xs font-medium text-blue-600 dark:text-blue-400 hover:underline"
            >
              <span>全部记录</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </button>
          }
        >
          <div className="divide-y divide-slate-100 dark:divide-zinc-800/80 max-h-[420px] overflow-y-auto">
            {loadingMedia && !mediaData ? (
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
            ) : !mediaData?.recent_deleted?.length ? (
              <div className="py-12 text-center text-sm text-ink-muted">
                暂无删除与回收记录
              </div>
            ) : (
              mediaData.recent_deleted.slice(0, 10).map((rec) => (
                <ActivityRow key={rec.id} rec={rec} kind="deleted" />
              ))
            )}
          </div>
        </Panel>
      </div>

      {/* 底部全宽：同步任务状态表 + 服务健康胶囊条 */}
      <Panel
        title="同步任务与服务健康状态"
        noPad
        right={
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onNavigate('accounts')}
              className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md bg-surface-badge border border-border-badge px-2.5 py-1 hover:border-blue-400 transition-colors"
            >
              <StatusDot
                on={(overview?.total_accounts ?? 0) > 0}
                label={`Google ${overview?.total_accounts ?? 0}`}
              />
            </button>
            <button
              type="button"
              onClick={() => onNavigate('storage')}
              className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md bg-surface-badge border border-border-badge px-2.5 py-1 hover:border-blue-400 transition-colors"
            >
              <StatusDot
                on={config.mount_checks.some((m) => m.enabled)}
                label={`哨兵 ${config.mount_checks.filter((m) => m.enabled).length}`}
              />
            </button>
            <button
              type="button"
              onClick={() => onNavigate('storage')}
              className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md bg-surface-badge border border-border-badge px-2.5 py-1 hover:border-blue-400 transition-colors"
            >
              <StatusDot
                on={config.rclone_targets.some((r) => r.enabled)}
                label={`Rclone ${config.rclone_targets.filter((r) => r.enabled).length}`}
              />
            </button>
            <button
              type="button"
              onClick={() => onNavigate('emby')}
              className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md bg-surface-badge border border-border-badge px-2.5 py-1 hover:border-blue-400 transition-colors"
            >
              <StatusDot
                on={!!mediaData?.emby_connected}
                label={`Emby ${config.emby_servers.filter((e) => e.enabled).length}`}
              />
            </button>
            <button
              type="button"
              onClick={() => onNavigate('logs')}
              className={btnGhostCls}
            >
              <HardDrive className="h-3.5 w-3.5" /> 运行日志
            </button>
          </div>
        }
      >
        <div className="overflow-x-auto">
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>任务名称</th>
                <th className={tableThCls}>模式</th>
                <th className={tableThCls}>网盘目录 → 本地输出</th>
                <th className={tableThCls}>源网盘 / 节点</th>
                <th className={tableThCls}>最近状态</th>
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
                  const firstMap = t.folder_mappings?.[0];
                  const srcPath = firstMap?.cloud_path || t.cloud_monitor_path;
                  const dstPath = firstMap?.strm_sub_dir
                    ? `${t.strm_output_dir.replace(/\/$/, '')}/${firstMap.strm_sub_dir}`
                    : t.strm_output_dir;
                  return (
                    <tr
                      key={t.id}
                      onClick={() => onNavigate('tasks')}
                      className="cursor-pointer hover:bg-slate-50/90 dark:hover:bg-zinc-800/50 transition-colors duration-150"
                    >
                      <td className={`${tableTdCls} font-medium whitespace-nowrap`}>
                        <button
                          type="button"
                          onClick={(e) => {
                            e.stopPropagation();
                            onNavigate('tasks');
                          }}
                          className="inline-flex items-center gap-2 text-left font-medium text-slate-900 dark:text-zinc-100 hover:text-blue-600 dark:hover:text-blue-400 rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors"
                        >
                          <StatusDot on={t.enabled} />
                          <span>{t.name}</span>
                        </button>
                      </td>
                      <td className={`${tableTdCls} whitespace-nowrap`}>
                        <span className="rounded-md bg-blue-50 dark:bg-blue-950/60 px-2 py-0.5 font-mono text-xs font-medium text-blue-600 dark:text-blue-400 uppercase">
                          {t.strm_mode === 'local' ? 'LOCAL 挂载' : t.cloud_link_type}
                        </span>
                      </td>
                      <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                        {srcPath} → {dstPath}
                      </td>
                      <td className={`${tableTdCls} font-mono text-xs text-ink-muted whitespace-nowrap`}>
                        {drv ? `${drv.drive_name} · ${drv.total_nodes.toLocaleString()}` : t.drive_id}
                      </td>
                      <td className={`${tableTdCls} font-mono text-xs text-ink-muted whitespace-nowrap`}>
                        {t.last_status || '就绪'}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </Panel>
    </div>
  );
}
