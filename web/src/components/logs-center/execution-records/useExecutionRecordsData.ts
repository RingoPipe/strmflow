import { useCallback, useEffect, useRef, useState } from 'react';
import type { DashboardMediaResp } from '../../../types/dashboard';
import type { SyncExecutionStats } from '../../../types/tasks';
import { authApi } from '../../../api/auth';
import { isAbortError } from '../../../api/client';
import { logsApi } from '../../../api/logs';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import type { RecordTabKey } from '../logsCenterTypes';

const MEDIA_ACTIVITY_LIMIT = 200;

export interface ExecutionRecordsDataState {
  history: [string, SyncExecutionStats][];
  mediaData: DashboardMediaResp | null;
  loading: boolean;
  initialLoading: boolean;
  loadRecords: (includeEmbyMedia?: boolean) => void;
}

export function useExecutionRecordsData(recordTab: RecordTabKey): ExecutionRecordsDataState {
  const [history, setHistory] = useState<[string, SyncExecutionStats][]>([]);
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(null);
  const [loading, setLoading] = useState(true);
  const [hasLoaded, setHasLoaded] = useState(false);
  const abortControllerRef = useRef<AbortController | null>(null);
  const mediaEnrichAbortRef = useRef<AbortController | null>(null);
  const mediaEnrichedRef = useRef(false);
  const historySeqRef = useRef(0);
  const mediaSeqRef = useRef(0);

  const loadRecords = useCallback((includeEmbyMedia = false) => {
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
  }, []);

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

  return {
    history,
    mediaData,
    loading,
    initialLoading: !hasLoaded && loading,
    loadRecords,
  };
}
