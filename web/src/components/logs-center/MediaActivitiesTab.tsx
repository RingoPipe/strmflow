import { ExternalLink, Film, FolderMinus, FolderPlus, ShieldCheck, Trash2 } from 'lucide-react';
import type { MediaActivityRecord } from '../../types';
import { formatCompactTime } from '../../utils/format';
import {
  Panel,
  SearchField,
  SkeletonListRows,
  TabPanel,
  ToggleButton,
  ToggleButtonGroup,
  Toolbar,
} from '../UiPrimitives';
import type { MediaKindFilter } from './logsCenterTypes';

interface MediaActivitiesTabProps {
  panelId: string;
  labelledBy: string;
  loading?: boolean;
  activities: MediaActivityRecord[];
  mediaKindFilter: MediaKindFilter;
  mediaSearch: string;
  onMediaKindFilterChange: (kind: MediaKindFilter) => void;
  onMediaSearchChange: (value: string) => void;
}

const MEDIA_KIND_OPTIONS: ReadonlyArray<readonly [MediaKindFilter, string]> = [
  ['ALL', '全部动态'],
  ['added', '仅新增/洗版'],
  ['deleted', '仅删除/回收'],
];

export function MediaActivitiesTab({
  panelId,
  labelledBy,
  loading = false,
  activities,
  mediaKindFilter,
  mediaSearch,
  onMediaKindFilterChange,
  onMediaSearchChange,
}: MediaActivitiesTabProps) {
  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="space-y-4">
      <Toolbar
        left={
          <div className="flex flex-wrap items-center gap-2.5">
            <ToggleButtonGroup
              ariaLabel="按媒体动态类型筛选"
              className="inline-flex rounded-lg border border-slate-200 dark:border-zinc-700 bg-surface-card p-0.5"
            >
              {MEDIA_KIND_OPTIONS.map(([k, lbl]) => (
                <ToggleButton
                  key={k}
                  pressed={mediaKindFilter === k}
                  onClick={() => onMediaKindFilterChange(k)}
                  className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${
                    mediaKindFilter === k
                      ? 'bg-blue-600 text-white'
                      : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                  }`}
                >
                  {lbl}
                </ToggleButton>
              ))}
            </ToggleButtonGroup>
            <SearchField
              value={mediaSearch}
              onChange={onMediaSearchChange}
              label="按剧名、文件名或任务搜索"
              placeholder="按剧名、文件名或任务搜索..."
              className="w-64"
            />
          </div>
        }
      />

      <Panel noPad>
        <div className="divide-y divide-slate-100 dark:divide-zinc-800">
          {loading ? (
            <SkeletonListRows
              rows={5}
              withAvatar
              avatarClassName="h-14 w-10 rounded-md shrink-0"
              label="加载媒体动态..."
            />
          ) : activities.length === 0 ? (
            <div className="py-12 text-center text-sm text-ink-muted">暂无匹配的媒体增删记录</div>
          ) : (
            activities.map((rec) => {
              const isAdd = rec.action === 'added' || rec.action === 'updated';
              const isSpared = rec.action === 'spared';
              const isFolderDel = rec.action === 'folder_deleted';
              const posterSrc = rec.poster_url || undefined;
              const t = formatCompactTime(rec.created_at);
              return (
                <div
                  key={rec.id}
                  className="flex items-center gap-4 px-5 py-3.5 hover:bg-slate-50/90 dark:hover:bg-zinc-800/50 transition-colors"
                >
                  {posterSrc ? (
                    <img
                      src={posterSrc}
                      alt={rec.media_title}
                      loading="lazy"
                      className="h-14 w-10 rounded-md object-cover border border-slate-200 dark:border-zinc-700 shrink-0"
                    />
                  ) : (
                    <div
                      className={`h-14 w-10 rounded-md border flex items-center justify-center shrink-0 ${
                        isAdd
                          ? 'bg-emerald-50 dark:bg-emerald-950/50 text-emerald-600 border-emerald-200/70 dark:border-emerald-900'
                          : isSpared
                            ? 'bg-amber-50 dark:bg-amber-950/50 text-amber-600 border-amber-200/70 dark:border-amber-900'
                            : 'bg-rose-50 dark:bg-rose-950/50 text-rose-600 border-rose-200/70 dark:border-rose-900'
                      }`}
                    >
                      {isAdd ? (
                        <Film className="h-4 w-4" />
                      ) : isSpared ? (
                        <ShieldCheck className="h-4 w-4" />
                      ) : (
                        <Trash2 className="h-4 w-4" />
                      )}
                    </div>
                  )}

                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      {rec.emby_web_url ? (
                        <a
                          href={rec.emby_web_url}
                          target="_blank"
                          rel="noreferrer"
                          className="font-semibold text-sm text-slate-900 dark:text-zinc-100 hover:text-blue-600 inline-flex items-center gap-1"
                        >
                          <span>{rec.media_title || rec.file_name}</span>
                          <ExternalLink className="h-3 w-3 opacity-60" />
                        </a>
                      ) : (
                        <span className="font-semibold text-sm text-slate-900 dark:text-zinc-100">
                          {rec.media_title || rec.file_name}
                        </span>
                      )}
                      {rec.episode_label && (
                        <span className="rounded bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 font-mono text-xs text-slate-600 dark:text-zinc-300">
                          {rec.episode_label}
                        </span>
                      )}
                      {isAdd ? (
                        <span className="inline-flex items-center gap-1 rounded bg-emerald-50 dark:bg-emerald-950/60 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-400">
                          <FolderPlus className="h-3 w-3" />
                          {rec.action === 'updated' ? '洗版更新' : '新增入库'}
                        </span>
                      ) : (
                        <span
                          className={`inline-flex items-center gap-1 rounded px-2 py-0.5 text-xs font-medium ${
                            isSpared
                              ? 'bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300'
                              : 'bg-rose-50 dark:bg-rose-950/60 text-rose-700 dark:text-rose-400'
                          }`}
                        >
                          <FolderMinus className="h-3 w-3" />
                          {isSpared ? '同名保护' : isFolderDel ? '整目录合并移除' : '单集移除'}
                        </span>
                      )}
                      {rec.meta_gc_count > 0 && (
                        <span className="rounded bg-violet-50 dark:bg-violet-950/60 px-2 py-0.5 font-mono text-xs text-violet-700 dark:text-violet-400">
                          同步回收 {rec.meta_gc_count} 个孤儿元数据
                        </span>
                      )}
                    </div>
                    <div className="font-mono text-xs text-ink-muted truncate">
                      {rec.rel_path || rec.file_name}
                    </div>
                  </div>

                  <div className="text-right shrink-0 space-y-0.5">
                    <div className="text-xs font-medium text-slate-600 dark:text-zinc-300">
                      {rec.task_name}
                    </div>
                    <div className="font-mono text-[11.5px] text-ink-muted">
                      {t.main} · {t.rel}
                    </div>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </Panel>
    </TabPanel>
  );
}
