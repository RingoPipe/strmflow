import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import type { DashboardMediaResp, SyncExecutionStats } from '../../types';
import { authApi } from '../../api/auth';
import { isAbortError } from '../../api/client';
import { logsApi } from '../../api/logs';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { getErrorMessage } from '../../utils/error';
import { ActivityPulseStrip } from '../ui/ActivityPulseStrip';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { PageHeader } from '../ui/PageHeader';
import { UnderlineTabs } from '../ui/UnderlineTabs';
import { btnSecondaryCls } from '../ui/styles';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import { ExecutionBatchesTab } from './ExecutionBatchesTab';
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

const executionDetailModalLoader = createRetryableLazy(() =>
  import('./ExecutionDetailModal').then((m) => ({ default: m.ExecutionDetailModal }))
);

const MEDIA_ACTIVITY_LIMIT = 200;

export function ExecutionRecordsView({ notify }: { notify: LogsNotifyFn }) {
  const [recordTab, setRecordTab] = useState<RecordTabKey>('batches');
  const recordsTabPrefix = useId();
  useSubPageTitle(recordTab === 'media' ? '媒体增删明细' : '执行批次记录');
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
  const [loading, setLoading] = useState(true);
  const [hasLoaded, setHasLoaded] = useState(false);
  const abortControllerRef = useRef<AbortController | null>(null);
  const mediaEnrichAbortRef = useRef<AbortController | null>(null);
  const mediaEnrichedRef = useRef(false);
  const historySeqRef = useRef(0);
  const mediaSeqRef = useRef(0);

  const loadRecords = useCallback(
    (includeEmbyMedia = false) => {
      abortControllerRef.current?.abort();
      mediaEnrichAbortRef.current?.abort();
      const controller = new AbortController();
      abortControllerRef.current = controller;
      const historyReqId = ++historySeqRef.current;
      const mediaReqId = ++mediaSeqRef.current;

      setLoading(true);

      void logsApi
        .listHistory({ signal: controller.signal })
        .then((hist) => {
          if (controller.signal.aborted || historySeqRef.current !== historyReqId) return;
          setHistory(hist);
        })
        .catch((e: unknown) => {
          if (
            controller.signal.aborted ||
            historySeqRef.current !== historyReqId ||
            isAbortError(e)
          ) {
            return;
          }
          notify('error', getErrorMessage(e));
        })
        .finally(() => {
          if (controller.signal.aborted || historySeqRef.current !== historyReqId) return;
          setLoading(false);
          setHasLoaded(true);
        });

      const fetchMedia = includeEmbyMedia
        ? authApi.getDashboardMedia({ limit: MEDIA_ACTIVITY_LIMIT, signal: controller.signal })
        : authApi.getDashboardMedia({
            includeEmby: false,
            limit: MEDIA_ACTIVITY_LIMIT,
            signal: controller.signal,
          });
      if (!includeEmbyMedia) {
        mediaEnrichedRef.current = false;
      }
      void fetchMedia
        .then((media) => {
          if (controller.signal.aborted || mediaSeqRef.current !== mediaReqId) return;
          if (includeEmbyMedia || media.emby_connected) {
            mediaEnrichedRef.current = true;
          }
          setMediaData(media);
        })
        .catch(() => {
          // Tolerate media endpoint failure gracefully; keep previous snapshot
        });
    },
    [notify]
  );

  useEffect(() => {
    loadRecords(false);
    return () => {
      abortControllerRef.current?.abort();
      abortControllerRef.current = null;
      mediaEnrichAbortRef.current?.abort();
      mediaEnrichAbortRef.current = null;
    };
  }, [loadRecords]);

  useEffect(() => {
    if (recordTab !== 'media' || mediaEnrichedRef.current || mediaData?.emby_connected) {
      return;
    }
    const allRecs = [...(mediaData?.recent_added ?? []), ...(mediaData?.recent_deleted ?? [])];
    if (allRecs.length === 0 || allRecs.some((r) => Boolean(r.poster_url))) {
      return;
    }
    mediaEnrichedRef.current = true;
    mediaEnrichAbortRef.current?.abort();
    const controller = new AbortController();
    mediaEnrichAbortRef.current = controller;
    const enrichSeq = ++mediaSeqRef.current;
    let settled = false;
    void authApi
      .getDashboardMedia({ limit: MEDIA_ACTIVITY_LIMIT, signal: controller.signal })
      .then((media) => {
        settled = true;
        if (controller.signal.aborted || mediaSeqRef.current !== enrichSeq) return;
        setMediaData(media);
      })
      .catch((err: unknown) => {
        settled = true;
        if (controller.signal.aborted || isAbortError(err)) return;
        mediaEnrichedRef.current = false;
      });
    return () => {
      if (!settled) {
        mediaEnrichedRef.current = false;
      }
      controller.abort();
    };
  }, [recordTab, mediaData]);

  const taskNames = useMemo(
    () => Array.from(new Set(history.map(([, s]) => s.task_name).filter(Boolean))),
    [history]
  );

  const availableModes = useMemo(
    () => Array.from(new Set(history.map(([, s]) => s.mode).filter(Boolean))),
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

  const initialLoading = !hasLoaded && loading;

  const activityBuckets = useMemo(() => {
    const slots = 16;
    const recent = history.slice(0, slots).reverse();
    const padded = Array.from({ length: slots }, (_, idx) => {
      const entry = recent[idx - (slots - recent.length)];
      if (!entry) return { count: 0, hasError: false };
      const [, st] = entry;
      return {
        count: st.strm_created + st.strm_updated + st.strm_deleted + (st.errors?.length ?? 0),
        hasError: (st.errors?.length ?? 0) > 0,
      };
    });
    return padded;
  }, [history]);

  return (
    <div className="space-y-5">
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
            onClick={() => loadRecords(recordTab === 'media')}
            className={btnSecondaryCls}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`}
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

      <LazyModalPresence data={detail}>
        {(activeDetail, open) => (
          <LazyModalSlot
            loader={executionDetailModalLoader}
            open={open}
            label="执行明细"
            contextDescription="当前执行记录筛选状态已保留"
            onClose={() => setDetail(null)}
            render={(ExecutionDetailModal) => (
              <ExecutionDetailModal
                open={open}
                detail={activeDetail}
                onClose={() => setDetail(null)}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
