import { useEffect, useMemo, useRef, useState } from 'react';
import type { AppConfig, MoviePilotConfig, MpTemplateParseResult } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { isValidHttpUrl } from './embyPluginHelpers';

const DEFAULT_MOVIEPILOT_CONFIG: MoviePilotConfig = {
  enabled: false,
  host: '',
  api_key: '',
  movie_rename_format: '',
  tv_rename_format: '',
  enable_recognize_fallback: false,
  timeout_seconds: 3,
};

interface UseMoviePilotStateParams {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useMoviePilotState({ config, onSaveConfig }: UseMoviePilotStateParams) {
  const normalizedMp = useMemo<MoviePilotConfig>(
    () => ({ ...DEFAULT_MOVIEPILOT_CONFIG, ...(config.moviepilot ?? {}) }),
    [config.moviepilot]
  );
  const {
    draft: mpCfg,
    setDraft: setMpCfg,
    isDirty: isMpDirty,
    reset: resetMpDraft,
    runSave: runSaveMp,
  } = useConfigDraft(normalizedMp);
  const [savingMp, setSavingMp] = useState(false);
  const mountedRef = useRef(true);
  const savingRef = useRef(false);
  const { loading: testingMp, run: runTestMpConnection } = useAbortableRequest();
  const { loading: syncingMp, run: runSyncMpTemplates } = useAbortableRequest();
  const { loading: testingParse, run: runTestMpParse } = useAbortableRequest();
  const [parseResult, setParseResult] = useState<MpTemplateParseResult | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const saveMpConfig = async () => {
    if (savingRef.current) return;
    if (mpCfg.host.trim() && !isValidHttpUrl(mpCfg.host)) {
      notify('error', 'MoviePilot 服务地址需为有效的 http:// 或 https:// URL');
      return;
    }
    const clampedTimeout = Math.min(
      15,
      Math.max(1, Number.isFinite(mpCfg.timeout_seconds) ? Math.floor(mpCfg.timeout_seconds) : 3)
    );
    savingRef.current = true;
    setSavingMp(true);
    try {
      await runSaveMp(() =>
        onSaveConfig({
          ...config,
          moviepilot: { ...mpCfg, timeout_seconds: clampedTimeout },
        })
      );
      if (mountedRef.current) {
        notify('success', '识别模板与 MoviePilot 配置已保存');
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSavingMp(false);
      }
    }
  };

  const testMpConnection = async () => {
    const snapshot = mpCfg;
    await runTestMpConnection((signal) => integrationsApi.testMoviePilot(snapshot, { signal }), {
      onSuccess: (res) => {
        notify('success', res.message);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  const syncMpTemplates = async () => {
    const snapshot = mpCfg;
    await runSyncMpTemplates(
      (signal) => integrationsApi.syncMoviePilotTemplates(snapshot, { signal }),
      {
        onSuccess: (res) => {
          if (res.movie_rename_format || res.tv_rename_format) {
            setMpCfg((prev) => ({
              ...prev,
              movie_rename_format: res.movie_rename_format || prev.movie_rename_format,
              tv_rename_format: res.tv_rename_format || prev.tv_rename_format,
            }));
          }
          notify('success', `${res.message}（请点击保存使其生效）`);
        },
        onError: (e) => {
          notify('error', getErrorMessage(e));
        },
      }
    );
  };

  const testMpParse = async (sample: string, mediaKind: string) => {
    const payload = {
      sample,
      media_kind: mediaKind,
      movie_rename_format: mpCfg.movie_rename_format,
      tv_rename_format: mpCfg.tv_rename_format,
    };
    await runTestMpParse((signal) => integrationsApi.testMoviePilotParse(payload, { signal }), {
      onSuccess: (res) => {
        setParseResult(res);
      },
      onError: (e) => {
        notify('error', getErrorMessage(e));
      },
    });
  };

  return {
    mpCfg,
    setMpCfg,
    isMpDirty,
    savingMp,
    setSavingMp,
    resetMpDraft,
    runSaveMp,
    saveMpConfig,
    testingMp,
    syncingMp,
    testingParse,
    parseResult,
    testMpConnection,
    syncMpTemplates,
    testMpParse,
  };
}
