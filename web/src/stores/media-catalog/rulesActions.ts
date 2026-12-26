import { isAbortError, isUnauthorizedError } from '../../api/client';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { notify } from '../toastStore';
import type { MediaMigrationRule } from '../../types/mediaCatalog';
import {
  getMediaCatalogState,
  isCurrentRulesRequest,
  nextRulesRequestSeq,
  setMediaCatalogState,
} from './state';

export async function loadMediaMigrationRules(forceRefresh = false): Promise<void> {
  if (!forceRefresh && getMediaCatalogState().rules !== null) {
    return;
  }
  const seq = nextRulesRequestSeq();
  setMediaCatalogState((prev) => ({ ...prev, rulesLoading: true }));
  try {
    const list = await mediaCatalogApi.listRules();
    if (!isCurrentRulesRequest(seq)) return;
    setMediaCatalogState((prev) => ({ ...prev, rules: list, rulesLoading: false }));
  } catch (err) {
    if (!isCurrentRulesRequest(seq)) return;
    setMediaCatalogState((prev) => ({ ...prev, rulesLoading: false }));
    if (isAbortError(err) || isUnauthorizedError(err)) return;
    notify('error', err instanceof Error ? err.message : '加载自动归档规则失败');
  }
}

export function setMediaMigrationRules(
  updater: (prev: MediaMigrationRule[]) => MediaMigrationRule[]
): void {
  nextRulesRequestSeq();
  setMediaCatalogState((prev) => ({
    ...prev,
    rules: updater(prev.rules ?? []),
    rulesLoading: false,
  }));
}
