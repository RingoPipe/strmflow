import { useId, useMemo, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { ActivityPulseStrip } from '../ui/ActivityPulseStrip';
import { PageHeader } from '../ui/PageHeader';
import { UnderlineTabs } from '../ui/UnderlineTabs';
import { btnSecondaryCls } from '../ui/styles';
import { ExecutionBatchesTab } from './ExecutionBatchesTab';
import { ExecutionSummaryCards } from './ExecutionSummaryCards';
import { MediaActivitiesTab } from './MediaActivitiesTab';
import { ExecutionDetailModalHost } from './execution-records/ExecutionDetailModalHost';
import {
  buildActivityBuckets,
  extractHistoryFilterOptions,
} from './execution-records/executionRecordsHelpers';
import { useExecutionRecordsData } from './execution-records/useExecutionRecordsData';
import {
  computeExecutionSummary,
  filterExecutionHistory,
  filterMediaActivities,
  hasEffectiveChanges,
} from './logsCenterHelpers';
import type { ExecutionDetailItem, MediaKindFilter, RecordTabKey } from './logsCenterTypes';

export function ExecutionRecordsView() {
  const [recordTab, setRecordTab] = useState<RecordTabKey>('batches');
  const recordsTabPrefix = useId();
  useSubPageTitle(recordTab === 'media' ? '媒体增删明细' : '执行批次记录');
  const batchesPanelId = `${recordsTabPrefix}-panel-batches`;
  const mediaPanelId = `${recordsTabPrefix}-panel-media`;
  const [onlyEffective, setOnlyEffective] = useState(true);
  const [taskFilter, setTaskFilter] = useState('ALL');
  const [modeFilter, setModeFilter] = useState('ALL');
  const [mediaSearch, setMediaSearch] = useState('');
  const [mediaKindFilter, setMediaKindFilter] = useState<MediaKindFilter>('ALL');
  const [detail, setDetail] = useState<ExecutionDetailItem | null>(null);

  const { history, mediaData, loading, initialLoading, loadRecords } =
    useExecutionRecordsData(recordTab);

  const { taskNames, availableModes } = useMemo(
    () => extractHistoryFilterOptions(history),
    [history]
  );

  const effectiveHistory = useMemo(
    () => history.filter(([, st]) => hasEffectiveChanges(st)),
    [history]
  );

  const filteredHistory = useMemo(
    () => filterExecutionHistory(history, onlyEffective, taskFilter, modeFilter),
    [history, onlyEffective, taskFilter, modeFilter]
  );

  const summaryStats = useMemo(
    () => computeExecutionSummary(history, effectiveHistory),
    [history, effectiveHistory]
  );

  const allMediaActivities = useMemo(
    () => filterMediaActivities(mediaData, mediaKindFilter, mediaSearch),
    [mediaData, mediaKindFilter, mediaSearch]
  );

  const activityBuckets = useMemo(() => buildActivityBuckets(history), [history]);

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-5">
      <PageHeader
        title="执行记录"
        count={history.length}
        description="追踪每次同步批次的变更统计、执行耗时与媒体入库/回收明细"
        meta={
          history.length > 0 ? (
            <ActivityPulseStrip buckets={activityBuckets} label="近期同步批次变更节拍" />
          ) : undefined
        }
        actions={
          <button
            type="button"
            aria-busy={loading}
            onClick={() => loadRecords(recordTab === 'media')}
            className={btnSecondaryCls}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${loading ? 'animate-spin motion-reduce:animate-none' : ''}`}
              aria-hidden="true"
            />
            刷新
          </button>
        }
      />

      <ExecutionSummaryCards summaryStats={summaryStats} loading={initialLoading} />

      <UnderlineTabs
        ariaLabel="执行记录视图"
        idPrefix={recordsTabPrefix}
        active={recordTab}
        onChange={setRecordTab}
        tabs={[
          {
            key: 'batches',
            label: '执行批次记录',
            count: filteredHistory.length,
            panelId: batchesPanelId,
          },
          {
            key: 'media',
            label: '媒体增删明细',
            count: allMediaActivities.length,
            panelId: mediaPanelId,
          },
        ]}
      />

      {recordTab === 'batches' ? (
        <ExecutionBatchesTab
          panelId={batchesPanelId}
          labelledBy={`${recordsTabPrefix}-tab-batches`}
          loading={initialLoading}
          historyCount={history.length}
          filteredHistory={filteredHistory}
          taskNames={taskNames}
          availableModes={availableModes}
          taskFilter={taskFilter}
          modeFilter={modeFilter}
          onlyEffective={onlyEffective}
          onTaskFilterChange={setTaskFilter}
          onModeFilterChange={setModeFilter}
          onOnlyEffectiveChange={setOnlyEffective}
          onSelectDetail={setDetail}
        />
      ) : (
        <MediaActivitiesTab
          panelId={mediaPanelId}
          labelledBy={`${recordsTabPrefix}-tab-media`}
          loading={initialLoading}
          activities={allMediaActivities}
          mediaKindFilter={mediaKindFilter}
          mediaSearch={mediaSearch}
          onMediaKindFilterChange={setMediaKindFilter}
          onMediaSearchChange={setMediaSearch}
        />
      )}

      <ExecutionDetailModalHost detail={detail} onClose={() => setDetail(null)} />
    </div>
  );
}
