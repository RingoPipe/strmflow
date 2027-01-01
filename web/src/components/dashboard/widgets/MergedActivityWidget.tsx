import { memo, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { ArrowRight } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { MediaActivityRecord } from '../../../types/dashboard';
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
  const tabButtonRefs = useRef<Partial<Record<ActivityTabKey, HTMLButtonElement | null>>>({});
  const [indicator, setIndicator] = useState<{ left: number; width: number } | null>(null);

  const safeAdded = useMemo(() => (Array.isArray(recentAdded) ? recentAdded : []), [recentAdded]);
  const safeDeleted = useMemo(
    () => (Array.isArray(recentDeleted) ? recentDeleted : []),
    [recentDeleted]
  );

  const tabOptions = useMemo<
    ReadonlyArray<{ value: ActivityTabKey; label: string; badge: number }>
  >(
    () => [
      { value: 'all', label: '全部', badge: safeAdded.length + safeDeleted.length },
      { value: 'added', label: '新增', badge: safeAdded.length },
      { value: 'deleted', label: '删除', badge: safeDeleted.length },
    ],
    [safeAdded.length, safeDeleted.length]
  );

  useLayoutEffect(() => {
    const activeBtn = tabButtonRefs.current[tab];
    if (!activeBtn) return;
    const nextLeft = activeBtn.offsetLeft;
    const nextWidth = activeBtn.offsetWidth;
    if (nextWidth > 0) {
      setIndicator((prev) =>
        prev && prev.left === nextLeft && prev.width === nextWidth
          ? prev
          : { left: nextLeft, width: nextWidth }
      );
    }
  }, [tab, safeAdded.length, safeDeleted.length]);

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
          <div
            role="group"
            aria-label="筛选媒体变更类型"
            className="relative inline-flex items-center h-7 rounded-lg border border-border-default bg-surface-subtle p-[2px]"
          >
            {indicator && (
              <span
                aria-hidden="true"
                style={{
                  width: `${indicator.width}px`,
                  transform: `translate3d(${indicator.left}px, 0, 0)`,
                }}
                className="pointer-events-none absolute top-[2px] bottom-[2px] left-0 rounded-[6px] bg-surface-card dark:bg-surface-elevated shadow-card transition-[transform,width] duration-200 ease-[var(--ease-spring)]"
              />
            )}
            {tabOptions.map((opt) => {
              const active = opt.value === tab;
              return (
                <button
                  key={opt.value}
                  ref={(el) => {
                    tabButtonRefs.current[opt.value] = el;
                  }}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setTab(opt.value)}
                  className={`relative z-10 inline-flex items-center justify-center gap-1 h-full rounded-[6px] px-2 text-[11.5px] leading-none font-medium transition-colors duration-150 whitespace-nowrap ${
                    active
                      ? indicator
                        ? 'text-ink-primary'
                        : 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                      : 'text-ink-secondary hover:text-ink-primary'
                  }`}
                >
                  <span>{opt.label}</span>
                  <span className="text-[10.5px] leading-none text-ink-muted tabular-nums">
                    {opt.badge}
                  </span>
                </button>
              );
            })}
          </div>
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

      <div key={`${variant}-${tab}`} className="flex-1 sf-panel-enter">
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
