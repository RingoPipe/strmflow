import { useEffect, useMemo, useRef, useState } from 'react';
import type { EmbyServerConfig } from '../../types/config';
import {
  type CloudMetaSyncPolicy,
  type EmbyForceRefreshInspectResp,
  type EmbyManualRefreshMode,
  integrationsApi,
} from '../../api/integrations';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { validateForceRefreshPath } from './embyPluginHelpers';

export function useEmbyForceRefresh(servers: EmbyServerConfig[]) {
  const [rawForceServerId, setForceServerId] = useState('');
  const forceServerId = useMemo(() => {
    if (!rawForceServerId) return '';
    return servers.some((s) => s.id === rawForceServerId) ? rawForceServerId : '';
  }, [servers, rawForceServerId]);

  useEffect(() => {
    if (rawForceServerId && !servers.some((s) => s.id === rawForceServerId)) {
      setForceServerId('');
    }
  }, [servers, rawForceServerId]);

  const [forcePath, setForcePathState] = useState('');
  const forceFieldErrors = useFieldErrors<'forcePath'>();
  const setForcePath = (value: string) => {
    setForcePathState(value);
    forceFieldErrors.clearField('forcePath');
  };
  const [refreshMode, setRefreshModeState] = useState<EmbyManualRefreshMode>('scan_files');
  const [cloudMetaSync, setCloudMetaSync] = useState<CloudMetaSyncPolicy>('none');
  const [replaceAllMeta, setReplaceAllMeta] = useState(false);
  const [replaceAllImages, setReplaceAllImages] = useState(false);
  const [syncExternalSubtitles, setSyncExternalSubtitles] = useState(false);
  const [extractMissingMediaInfo, setExtractMissingMediaInfo] = useState(false);
  const [forcing, setForcing] = useState(false);
  const [forceLogs, setForceLogs] = useState<string[]>([]);
  const [inspectResult, setInspectResult] = useState<EmbyForceRefreshInspectResp | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);
  const [inspectError, setInspectError] = useState('');
  const [inspectNonce, setInspectNonce] = useState(0);
  const mountedRef = useRef(true);
  const forcingRef = useRef(false);
  const forceAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      forceAbortRef.current?.abort();
      forceAbortRef.current = null;
    };
  }, []);

  const trimmedForcePath = forcePath.trim();

  useEffect(() => {
    if (!trimmedForcePath) {
      setInspectResult(null);
      setInspectError('');
      setInspectLoading(false);
      setCloudMetaSync('none');
      return;
    }
    const ctrl = new AbortController();
    setInspectLoading(true);
    setInspectError('');
    const timer = window.setTimeout(() => {
      void integrationsApi
        .inspectEmbyForceRefresh(trimmedForcePath, { signal: ctrl.signal })
        .then((res) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(res);
          setInspectLoading(false);
          if (!res.can_pull_cloud_meta) {
            setCloudMetaSync('none');
          }
        })
        .catch((e: unknown) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(null);
          setInspectError(getErrorMessage(e, '元数据状态探测失败'));
          setInspectLoading(false);
        });
    }, 250);
    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [trimmedForcePath, inspectNonce]);

  const setRefreshMode = (next: EmbyManualRefreshMode) => {
    setRefreshModeState(next);
    if (next === 'subtitles_only' && !syncExternalSubtitles && !extractMissingMediaInfo) {
      setSyncExternalSubtitles(true);
    }
  };

  const runForceRefresh = async () => {
    if (forcingRef.current) return;
    const selectedServer = forceServerId ? servers.find((s) => s.id === forceServerId) : undefined;
    if (selectedServer && !selectedServer.enabled) {
      notify('error', `服务器「${selectedServer.name}」已禁用，请先启用或切换目标服务器`);
      return;
    }
    const pathError = validateForceRefreshPath(forcePath);
    if (
      !forceFieldErrors.validate(() => ({
        forcePath: pathError || undefined,
      }))
    ) {
      if (pathError) notify('error', pathError);
      return;
    }
    if (refreshMode === 'subtitles_only' && !syncExternalSubtitles && !extractMissingMediaInfo) {
      notify('error', '仅神医同步模式请至少开启一项神医同步开关');
      return;
    }
    if (cloudMetaSync !== 'none' && inspectResult && !inspectResult.can_pull_cloud_meta) {
      notify('error', inspectResult.reason || '当前路径无可拉取的网盘元数据');
      return;
    }
    const controller = new AbortController();
    forceAbortRef.current = controller;
    forcingRef.current = true;
    setForcing(true);
    try {
      const isRefreshMetadata = refreshMode === 'refresh_metadata';
      const res = await integrationsApi.embyForceRefresh(
        {
          server_id: forceServerId || undefined,
          target_path: forcePath.trim(),
          refresh_mode: refreshMode,
          cloud_meta_sync: cloudMetaSync,
          replace_all_metadata: isRefreshMetadata ? replaceAllMeta : false,
          replace_all_images: isRefreshMetadata ? replaceAllImages : false,
          sync_external_subtitles: syncExternalSubtitles,
          extract_missing_media_info: extractMissingMediaInfo,
        },
        { signal: controller.signal }
      );
      if (!mountedRef.current || controller.signal.aborted) return;
      setForceLogs(Array.isArray(res?.results) ? res.results : []);
      if (cloudMetaSync !== 'none') {
        setInspectNonce((n) => n + 1);
      }
      if (res?.partial_failure) {
        const failedCount = res.failed_count ?? 1;
        notify('error', `部分服务器刷新失败（${failedCount} 台失败），请查看下方日志`);
      } else {
        notify('success', '已下发刷新指令');
      }
    } catch (e: unknown) {
      const isAbort =
        controller.signal.aborted || (e instanceof DOMException && e.name === 'AbortError');
      if (!isAbort && mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      if (forceAbortRef.current === controller) {
        forceAbortRef.current = null;
      }
      forcingRef.current = false;
      if (mountedRef.current) {
        setForcing(false);
      }
    }
  };

  return {
    forceServerId,
    setForceServerId,
    forcePath,
    setForcePath,
    forcePathError: forceFieldErrors.errors.forcePath,
    refreshMode,
    setRefreshMode,
    cloudMetaSync,
    setCloudMetaSync,
    inspectResult,
    inspectLoading,
    inspectError,
    replaceAllMeta,
    setReplaceAllMeta,
    replaceAllImages,
    setReplaceAllImages,
    syncExternalSubtitles,
    setSyncExternalSubtitles,
    extractMissingMediaInfo,
    setExtractMissingMediaInfo,
    forcing,
    forceLogs,
    runForceRefresh,
  };
}
