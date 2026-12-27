import { memo, useId, useMemo, useState } from 'react';
import { ArrowRight } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { MediaActivityRecord } from '../../../types/dashboard';
import { SegmentedControl } from '../../ui/SegmentedControl';
import { Skeleton } from '../../ui/Status';
import { MediaActivityRow } from '../MediaActivityRow';
import { MAX_ACTIVITY_FEED_ITEMS, type ActivityFeedKind } from '../mediaActivityHelpers';
import { ActivityCompactList } from './ActivityCompactList';

export interface MergedActivityWidgetProps {
  variant: string;
  recentAdded: MediaActivityRecord[] | undefined;
  recentDeleted: MediaActivityRecord[] | undefined;
  isLoading: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
}

type ActivityTabKey = 'all' | 'added' | 'deleted';

interface TaggedActivityRecord {
  record: MediaActivityRecord;
  kind: ActivityFeedKind;
  timestampMs: number;
}

function parseTs(ts?: string): number {
  if (!ts) return 0;
  const ms = new Date(ts).getTime();
  return Number.isFinite(ms) ? ms : 0;
}

export const MergedActivityWidget = memo(function MergedActivityWidget({
  variant,
  recentAdded,
  recentDeleted,
  isLoading,
  onNavigate,
}: MergedActivityWidgetProps) {
  const headingId = useId();
  const [tab, setTab] = useState<ActivityTabKey>('all');

  const safeAdded = useMemo(() => (Array.isArray(recentAdded) ? recentAdded : []), [recentAdded]);
  const safeDeleted = useMemo(
    () => (Array.isArray(recentDeleted) ? recentDeleted : []),
    [recentDeleted]
  );

  const taggedItems = useMemo<TaggedActivityRecord[]>(() => {
    const addedTagged: TaggedActivityRecord[] = safeAdded.map((record) => ({
      record,
      kind: 'added',
      timestampMs: parseTs(record.created_at),
    }));
    const deletedTagged: TaggedActivityRecord[] = safeDeleted.map((record) => ({
      record,
      kind: 'deleted',
      timestampMs: parseTs(record.created_at),
    }));
    if (tab === 'added') return addedTagged;
    if (tab === 'deleted') return deletedTagged;
    return [...addedTagged, ...deletedTagged].sort((a, b) => b.timestampMs - a.timestampMs);
  }, [safeAdded, safeDeleted, tab]);

  const kindByKey = useMemo(() => {
    const map = new Map<number, ActivityFeedKind>();
    for (const item of taggedItems) {
      map.set(item.record.id, item.kind);
    }
    return map;
  }, [taggedItems]);

  const visibleItems = taggedItems.slice(0, MAX_ACTIVITY_FEED_ITEMS);
  const emptyLabel =
    tab === 'added'
      ? '暂无新增入库动态'
      : tab === 'deleted'
        ? '近期无删除或清理操作'
        : '暂无媒体变更动态';

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[13.5px] font-semibold text-ink-primary truncate">
            入库与变更动态
          </h2>
          <SegmentedControl
            size="xs"
            ariaLabel="筛选媒体变更类型"
            value={tab}
            onChange={setTab}
            options={[
              { value: 'all', label: '全部', badge: safeAdded.length + safeDeleted.length },
              { value: 'added', label: '新增', badge: safeAdded.length },
              { value: 'deleted', label: '删除', badge: safeDeleted.length },
            ]}
          />
        </div>
        <button
          type="button"
          onClick={() => onNavigate('records')}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>同步记录</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="flex-1">
        {variant === 'compact' ? (
          <ActivityCompactList
            records={visibleItems.map((item) => item.record)}
            resolveKind={(rec) => kindByKey.get(rec.id) ?? 'added'}
            isLoading={isLoading}
            emptyLabel={emptyLabel}
            ariaLabel="入库与变更动态列表"
          />
        ) : isLoading ? (
          <div role="status" aria-busy="true" className="p-4 space-y-3">
            <span className="sr-only">加载入库与变更动态...</span>
            {[0, 1, 2].map((idx) => (
              <div key={idx} className="flex items-center gap-3.5">
                <Skeleton className="h-10 w-8 rounded-[6px] shrink-0" />
                <div className="flex-1 space-y-2">
                  <Skeleton className="h-3.5 w-2/3" />
                  <Skeleton className="h-3 w-1/2" />
                </div>
              </div>
            ))}
          </div>
        ) : visibleItems.length === 0 ? (
          <div aria-live="polite" className="py-10 text-center text-sm text-ink-muted">
            {emptyLabel}
          </div>
        ) : (
          <div
            tabIndex={0}
            role="region"
            aria-label="入库与变更动态列表"
            className="max-h-[400px] overflow-y-auto sf-no-scrollbar overscroll-y-contain focus-visible:outline-offset-[-2px]"
          >
            <ul className="inset-divider-list">
              {visibleItems.map((item) => (
                <li key={`${item.kind}-${item.record.id}`}>
                  <MediaActivityRow rec={item.record} kind={item.kind} />
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </section>
  );
});
