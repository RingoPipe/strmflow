import { ExternalLink, Film, ShieldCheck, Trash2 } from 'lucide-react';
import type { MediaActivityRecord } from '../../types/dashboard';
import { formatCompactTime } from '../../utils/format';
import { LiveStatus, SkeletonListRows } from '../ui/Status';
import { MetaTag, StatusDotLabel } from '../ui/PrecisionPrimitives';
import { PathDisplay } from '../ui/PathDisplay';
import { SearchField } from '../ui/FormControls';
import { TabPanel } from '../ui/UnderlineTabs';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { Toolbar } from '../ui/Layout';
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
  const statusMessage = loading
    ? ''
    : activities.length === 0
      ? '暂无匹配的媒体增删记录'
      : `当前显示 ${activities.length} 条媒体增删记录`;

  return (
    <TabPanel id={panelId} labelledBy={labelledBy} className="relative space-y-4">
      <Toolbar
        title="媒体增删动态"
        count={activities.length}
        left={
          <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2.5 w-full sm:w-auto">
            <ToggleButtonGroup
              ariaLabel="按媒体动态类型筛选"
              className="inline-flex flex-wrap w-full sm:w-auto rounded-lg border border-border-default bg-surface-subtle p-0.5"
            >
              {MEDIA_KIND_OPTIONS.map(([k, lbl]) => (
                <ToggleButton
                  key={k}
                  pressed={mediaKindFilter === k}
                  onClick={() => onMediaKindFilterChange(k)}
                  className={`flex-1 sm:flex-initial rounded-[6px] px-2.5 sm:px-3 min-h-[40px] lg:min-h-0 py-1 text-xs font-medium transition-[color,background-color,box-shadow] duration-150 ${
                    mediaKindFilter === k
                      ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                      : 'text-ink-secondary hover:text-ink-primary'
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
              className="w-full sm:w-64"
            />
          </div>
        }
      />

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        <div className="inset-divider-list">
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
              const tone = isAdd
                ? rec.action === 'updated'
                  ? 'neutral'
                  : 'good'
                : isSpared
                  ? 'warn'
                  : 'bad';
              const actionText = isAdd
                ? rec.action === 'updated'
                  ? '洗版更新'
                  : '新增入库'
                : isSpared
                  ? '同名保护'
                  : isFolderDel
                    ? '整目录合并移除'
                    : '单集移除';

              return (
                <div
                  key={rec.id}
                  className="flex items-center gap-3 sm:gap-4 px-3.5 sm:px-5 py-3 sm:py-3.5 hover:bg-surface-subtle/55 transition-colors duration-100"
                >
                  {posterSrc ? (
                    <img
                      src={posterSrc}
                      alt={rec.media_title}
                      loading="lazy"
                      className="h-14 w-10 rounded-md object-cover border border-border-default shrink-0"
                    />
                  ) : (
                    <div className="h-14 w-10 rounded-md border border-border-default bg-surface-subtle text-ink-muted flex items-center justify-center shrink-0">
                      {isAdd ? (
                        <Film className="h-4 w-4" aria-hidden="true" />
                      ) : isSpared ? (
                        <ShieldCheck className="h-4 w-4" aria-hidden="true" />
                      ) : (
                        <Trash2 className="h-4 w-4" aria-hidden="true" />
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
                          className="font-semibold text-sm text-ink-primary hover:underline inline-flex items-center gap-1"
                        >
                          <span>{rec.media_title || rec.file_name}</span>
                          <ExternalLink className="h-3 w-3 opacity-60" aria-hidden="true" />
                        </a>
                      ) : (
                        <span className="font-semibold text-sm text-ink-primary">
                          {rec.media_title || rec.file_name}
                        </span>
                      )}
                      {rec.episode_label && <MetaTag>{rec.episode_label}</MetaTag>}
                      <StatusDotLabel tone={tone} label={actionText} />
                      {rec.meta_gc_count > 0 && (
                        <MetaTag>同步回收 {rec.meta_gc_count} 个孤儿元数据</MetaTag>
                      )}
                    </div>
                    <div className="min-w-0">
                      <PathDisplay
                        value={rec.rel_path || rec.file_name}
                        className="text-xs text-ink-muted"
                      />
                    </div>
                  </div>

                  <div className="text-right shrink-0 space-y-0.5">
                    <div className="text-xs font-medium text-ink-secondary">{rec.task_name}</div>
                    <div className="font-mono text-[11.5px] text-ink-muted tabular-nums">
                      {t.main} · {t.rel}
                    </div>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
      <LiveStatus visuallyHidden ready={!loading} debounceMs={250} message={statusMessage} />
    </TabPanel>
  );
}
