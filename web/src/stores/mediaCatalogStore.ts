import { useSyncExternalStore } from 'react';
import { mediaCatalogApi } from '../api/mediaCatalog';
import { tasksApi } from '../api/tasks';
import { registerSessionResetHandler } from './sessionResetRegistry';
import { notify } from './toastStore';
import type {
  MediaCatalogEntryDetail,
  MediaCatalogListResp,
  MediaMigrationRule,
} from '../types/mediaCatalog';
import type { SyncTask } from '../types/tasks';

export type MediaMigrationSubTab = 'wall' | 'rules';
export type MediaMigrationStatusFilter =
  'all' | 'ready' | 'season_ended' | 'series_ended' | 'airing';
export type PosterWallDensity = 'compact' | 'comfortable';

export interface MediaCatalogStoreState {
  tasks: SyncTask[];
  tasksLoaded: boolean;
  subTab: MediaMigrationSubTab;
  srcTaskId: string;
  dstTaskId: string;
  filter: MediaMigrationStatusFilter;
  density: PosterWallDensity;
  search: string;
  catalogByTaskId: Record<string, MediaCatalogListResp>;
  loadingTaskId: string | null;
  detailByKey: Record<string, MediaCatalogEntryDetail>;
  rules: MediaMigrationRule[] | null;
  rulesLoading: boolean;
  posterBust: number;
}

const PREFS_STORAGE_KEY = 'strmflow.mediaMigration.prefs.v1';

interface StoredPrefs {
  srcTaskId?: string;
  dstTaskId?: string;
  subTab?: MediaMigrationSubTab;
  filter?: MediaMigrationStatusFilter;
  density?: PosterWallDensity;
}

const VALID_SUB_TABS: readonly MediaMigrationSubTab[] = ['wall', 'rules'];
const VALID_FILTERS: readonly MediaMigrationStatusFilter[] = [
  'all',
  'ready',
  'season_ended',
  'series_ended',
  'airing',
];
const VALID_DENSITIES: readonly PosterWallDensity[] = ['compact', 'comfortable'];

function readStoredPrefs(): StoredPrefs {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = window.localStorage.getItem(PREFS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const prefs: StoredPrefs = {};
    if (typeof parsed.srcTaskId === 'string') prefs.srcTaskId = parsed.srcTaskId;
    if (typeof parsed.dstTaskId === 'string') prefs.dstTaskId = parsed.dstTaskId;
    if (VALID_SUB_TABS.includes(parsed.subTab as MediaMigrationSubTab)) {
      prefs.subTab = parsed.subTab as MediaMigrationSubTab;
    }
    if (VALID_FILTERS.includes(parsed.filter as MediaMigrationStatusFilter)) {
      prefs.filter = parsed.filter as MediaMigrationStatusFilter;
    }
    if (VALID_DENSITIES.includes(parsed.density as PosterWallDensity)) {
      prefs.density = parsed.density as PosterWallDensity;
    }
    return prefs;
  } catch {
    return {};
  }
}

function writeStoredPrefs(next: MediaCatalogStoreState): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return;
    const payload: StoredPrefs = {
      srcTaskId: next.srcTaskId,
      dstTaskId: next.dstTaskId,
      subTab: next.subTab,
      filter: next.filter,
      density: next.density,
    };
    window.localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify(payload));
  } catch {
    // Ignore storage quota or private mode errors
  }
}

function createInitialState(): MediaCatalogStoreState {
  const prefs = readStoredPrefs();
  return {
    tasks: [],
    tasksLoaded: false,
    subTab: prefs.subTab ?? 'wall',
    srcTaskId: prefs.srcTaskId ?? '',
    dstTaskId: prefs.dstTaskId ?? '',
    filter: prefs.filter ?? 'all',
    density: prefs.density ?? 'compact',
    search: '',
    catalogByTaskId: {},
    loadingTaskId: null,
    detailByKey: {},
    rules: null,
    rulesLoading: false,
    posterBust: 0,
  };
}

let state: MediaCatalogStoreState = createInitialState();
const listeners = new Set<() => void>();
let catalogAbort: AbortController | null = null;
let catalogReqSeq = 0;
let rulesReqSeq = 0;

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

function setState(updater: (prev: MediaCatalogStoreState) => MediaCatalogStoreState): void {
  const next = updater(state);
  if (next === state) return;
  state = next;
  emit();
}

function isAbortError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false;
  const name = (err as { name?: unknown }).name;
  return name === 'AbortError';
}

function abortInFlightCatalog(): void {
  catalogReqSeq += 1;
  if (catalogAbort) {
    catalogAbort.abort();
    catalogAbort = null;
  }
}

export function getMediaCatalogState(): MediaCatalogStoreState {
  return state;
}

export function useMediaCatalogStore(): MediaCatalogStoreState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    getMediaCatalogState,
    getMediaCatalogState
  );
}

export async function ensureMediaMigrationTasks(force = false): Promise<void> {
  if (state.tasksLoaded && !force && state.tasks.length > 0) {
    if (state.srcTaskId && !state.catalogByTaskId[state.srcTaskId] && !state.loadingTaskId) {
      await loadMediaCatalog(state.srcTaskId, false);
    }
    return;
  }
  try {
    const list = await tasksApi.listTasks();
    const validIds = new Set(list.map((t) => t.id));
    const nextSrc =
      state.srcTaskId && validIds.has(state.srcTaskId) ? state.srcTaskId : (list[0]?.id ?? '');
    const nextDst =
      state.dstTaskId && validIds.has(state.dstTaskId) && state.dstTaskId !== nextSrc
        ? state.dstTaskId
        : (list.find((t) => t.id !== nextSrc)?.id ?? '');

    setState((prev) => {
      const updated: MediaCatalogStoreState = {
        ...prev,
        tasks: list,
        tasksLoaded: true,
        srcTaskId: nextSrc,
        dstTaskId: nextDst,
      };
      writeStoredPrefs(updated);
      return updated;
    });

    if (nextSrc && !state.catalogByTaskId[nextSrc]) {
      await loadMediaCatalog(nextSrc, false);
    }
  } catch (err) {
    notify('error', err instanceof Error ? err.message : '加载同步任务失败');
  }
}

export async function loadMediaCatalog(taskId: string, forceRefresh = false): Promise<void> {
  if (!taskId) return;
  if (!forceRefresh && state.catalogByTaskId[taskId]) {
    if (state.loadingTaskId !== null) {
      abortInFlightCatalog();
      setState((prev) => ({ ...prev, loadingTaskId: null }));
    }
    return;
  }

  abortInFlightCatalog();
  const controller = new AbortController();
  catalogAbort = controller;
  const seq = catalogReqSeq;

  setState((prev) => ({ ...prev, loadingTaskId: taskId }));

  try {
    const resp = await mediaCatalogApi.listEntries(taskId, forceRefresh, {
      signal: controller.signal,
    });
    if (seq !== catalogReqSeq || controller.signal.aborted) {
      return;
    }
    catalogAbort = null;
    setState((prev) => ({
      ...prev,
      catalogByTaskId: {
        ...prev.catalogByTaskId,
        [taskId]: resp,
      },
      loadingTaskId: prev.loadingTaskId === taskId ? null : prev.loadingTaskId,
      posterBust: forceRefresh ? Date.now() : prev.posterBust,
    }));
  } catch (err) {
    if (seq !== catalogReqSeq || controller.signal.aborted || isAbortError(err)) {
      return;
    }
    catalogAbort = null;
    setState((prev) => ({
      ...prev,
      loadingTaskId: prev.loadingTaskId === taskId ? null : prev.loadingTaskId,
    }));
    notify('error', err instanceof Error ? err.message : '扫描媒体条目失败');
  }
}

export function selectMediaSrcTask(nextTaskId: string): void {
  if (nextTaskId === state.srcTaskId) return;
  abortInFlightCatalog();
  setState((prev) => {
    const nextDst =
      prev.dstTaskId === nextTaskId
        ? (prev.tasks.find((t) => t.id !== nextTaskId)?.id ?? '')
        : prev.dstTaskId;
    const updated: MediaCatalogStoreState = {
      ...prev,
      srcTaskId: nextTaskId,
      dstTaskId: nextDst,
      loadingTaskId: null,
    };
    writeStoredPrefs(updated);
    return updated;
  });
  if (nextTaskId && !state.catalogByTaskId[nextTaskId]) {
    void loadMediaCatalog(nextTaskId, false);
  }
}

export function selectMediaDstTask(nextDstId: string): void {
  if (nextDstId === state.dstTaskId) return;
  setState((prev) => {
    const updated = { ...prev, dstTaskId: nextDstId };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaSubTab(subTab: MediaMigrationSubTab): void {
  if (subTab === state.subTab) return;
  setState((prev) => {
    const updated = { ...prev, subTab };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaFilter(filter: MediaMigrationStatusFilter): void {
  if (filter === state.filter) return;
  setState((prev) => {
    const updated = { ...prev, filter };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setPosterWallDensity(density: PosterWallDensity): void {
  if (density === state.density) return;
  setState((prev) => {
    const updated = { ...prev, density };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaSearch(search: string): void {
  if (search === state.search) return;
  setState((prev) => ({ ...prev, search }));
}

export function cacheMediaEntryDetail(
  taskId: string,
  folderId: string,
  detail: MediaCatalogEntryDetail
): void {
  const key = `${taskId}:${folderId}`;
  setState((prev) => ({
    ...prev,
    detailByKey: {
      ...prev.detailByKey,
      [key]: detail,
    },
  }));
}

export function invalidateMediaTaskCache(taskId: string): void {
  if (!taskId) return;
  setState((prev) => {
    const nextCatalog = { ...prev.catalogByTaskId };
    delete nextCatalog[taskId];
    const nextDetails: Record<string, MediaCatalogEntryDetail> = {};
    const prefix = `${taskId}:`;
    for (const [k, v] of Object.entries(prev.detailByKey)) {
      if (!k.startsWith(prefix)) {
        nextDetails[k] = v;
      }
    }
    return {
      ...prev,
      catalogByTaskId: nextCatalog,
      detailByKey: nextDetails,
    };
  });
}

export async function loadMediaMigrationRules(forceRefresh = false): Promise<void> {
  if (!forceRefresh && state.rules !== null) {
    return;
  }
  const seq = ++rulesReqSeq;
  setState((prev) => ({ ...prev, rulesLoading: true }));
  try {
    const list = await mediaCatalogApi.listRules();
    if (seq !== rulesReqSeq) return;
    setState((prev) => ({ ...prev, rules: list, rulesLoading: false }));
  } catch (err) {
    if (seq !== rulesReqSeq) return;
    setState((prev) => ({ ...prev, rulesLoading: false }));
    notify('error', err instanceof Error ? err.message : '加载自动归档规则失败');
  }
}

export function setMediaMigrationRules(
  updater: (prev: MediaMigrationRule[]) => MediaMigrationRule[]
): void {
  setState((prev) => ({
    ...prev,
    rules: updater(prev.rules ?? []),
  }));
}

export function resetMediaCatalogStore(clearPrefs = false): void {
  abortInFlightCatalog();
  rulesReqSeq += 1;
  if (clearPrefs) {
    try {
      if (typeof window !== 'undefined' && window.localStorage) {
        window.localStorage.removeItem(PREFS_STORAGE_KEY);
      }
    } catch {
      // Ignore storage cleanup errors
    }
  }
  state = createInitialState();
  emit();
}

registerSessionResetHandler(() => resetMediaCatalogStore(false));
