import { memo, useCallback, useId } from 'react';
import { ArrowRight } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { MediaActivityRecord } from '../../../types/dashboard';
import { MediaActivityFeedPanel } from '../MediaActivityFeedPanel';
import { ActivityCompactList } from './ActivityCompactList';

export interface RecentAddedWidgetProps {
  variant: string;
  records: MediaActivityRecord[] | undefined;
  isLoading: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const RecentAddedWidget = memo(function RecentAddedWidget({
  variant,
  records,
  isLoading,
  onNavigate,
}: RecentAddedWidgetProps) {
  const headingId = useId();
  const handleNavigateRecords = useCallback(() => onNavigate('records'), [onNavigate]);

  if (variant !== 'compact') {
    return (
      <MediaActivityFeedPanel
        title="最近新增与洗版"
        actionLabel="全部动态"
        emptyLabel="暂无新增入库动态"
        kind="added"
        records={records}
        isLoading={isLoading}
        onNavigateRecords={handleNavigateRecords}
      />
    );
  }

  const safeRecords = Array.isArray(records) ? records : [];

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[13.5px] font-semibold text-ink-primary truncate">
            最近新增与洗版
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
            {safeRecords.length}
          </span>
        </div>
        <button
          type="button"
          onClick={handleNavigateRecords}
          className="inline-flex items-center gap-1 min-h-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>全部</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
      <div className="flex-1">
        <ActivityCompactList
          records={safeRecords}
          resolveKind={() => 'added'}
          isLoading={isLoading}
          emptyLabel="暂无新增入库动态"
          ariaLabel="最近新增与洗版列表"
        />
      </div>
    </section>
  );
});
