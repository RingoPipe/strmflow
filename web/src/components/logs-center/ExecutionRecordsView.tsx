import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import type { DashboardMediaResp, SyncExecutionStats } from '../../types';
import { authApi } from '../../api/auth';
import { logsApi } from '../../api/logs';
import { getErrorMessage } from '../../utils/error';
import { LazyModalPresence, UnderlineTabs, btnSecondaryCls } from '../UiPrimitives';
import { ExecutionBatchesTab } from './ExecutionBatchesTab';
import { ExecutionDetailModal } from './ExecutionDetailModal';
import { ExecutionSummaryCards } from './ExecutionSummaryCards';
import { MediaActivitiesTab } from './MediaActivitiesTab';
import {
  computeExecutionSummary,
  filterExecutionHistory,
  filterMediaActivities,
  hasEffectiveChanges,
} from './logsCenterHelpers';
import type {
  ExecutionDetailItem,
  LogsNotifyFn,
  MediaKindFilter,
  RecordTabKey,
} from './logsCenterTypes';

export function ExecutionRecordsView({ notify }: { notify: LogsNotifyFn }) {
  const [recordTab, setRecordTab] = useState<RecordTabKey>('batches');
  const recordsTabPrefix = useId();
  const batchesPanelId = `${recordsTabPrefix}-panel-batches`;
  const mediaPanelId = `${recordsTabPrefix}-panel-media`;
  const [history, setHistory] = useState<[string, SyncExecutionStats][]>([]);
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(null);
  const [onlyEffective, setOnlyEffective] = useState(true);
  const [taskFilter, setTaskFilter] = useState('ALL');
  const [modeFilter, setModeFilter] = useState('ALL');
  const [mediaSearch, setMediaSearch] = useState('');
  const [mediaKindFilter, setMediaKindFilter] = useState<MediaKindFilter>('ALL');
  const [detail, setDetail] = useState<ExecutionDetailItem | null>(null);
  const [loading, setLoading] = useState(false);

  const loadRecords = useCallback(async () => {
    setLoading(true);
    try {
      const [hist, media] = await Promise.all([
        logsApi.listHistory(),
        authApi.getDashboardMedia().catch(() => null),
      ]);
      setHistory(hist);
      if (media) setMediaData(media);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [notify]);

  useEffect(() => {
    loadRecords();
  }, [loadRecords]);

  const taskNames = useMemo(
    () => Array.from(new Set(history.map(([, s]) => s.task_name).filter(Boolean))),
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

  return (
    <div className="space-y-5">
      <ExecutionSummaryCards summaryStats={summaryStats} />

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
        right={
          <button type="button" onClick={loadRecords} className={btnSecondaryCls}>
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} /> 刷新
          </button>
        }
      />

      {recordTab === 'batches' ? (
        <ExecutionBatchesTab
          panelId={batchesPanelId}
          labelledBy={`${recordsTabPrefix}-tab-batches`}
          historyCount={history.length}
          filteredHistory={filteredHistory}
          taskNames={taskNames}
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
          activities={allMediaActivities}
          mediaKindFilter={mediaKindFilter}
          mediaSearch={mediaSearch}
          onMediaKindFilterChange={setMediaKindFilter}
          onMediaSearchChange={setMediaSearch}
        />
      )}

      <LazyModalPresence data={detail}>
        {(activeDetail, open) => (
          <ExecutionDetailModal open={open} detail={activeDetail} onClose={() => setDetail(null)} />
        )}
      </LazyModalPresence>
    </div>
  );
}
