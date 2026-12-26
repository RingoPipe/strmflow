import { clearStoredPrefs, readStoredPrefs } from './prefs';
import type { MediaCatalogStoreState } from './types';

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
let tasksReqSeq = 0;
let rulesReqSeq = 0;

function emit(): void {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

export function getMediaCatalogState(): MediaCatalogStoreState {
  return state;
}

export function subscribeMediaCatalog(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function setMediaCatalogState(
  updater: (prev: MediaCatalogStoreState) => MediaCatalogStoreState
): void {
  const next = updater(state);
  if (next === state) return;
  state = next;
  emit();
}

export function abortInFlightCatalog(): void {
  catalogReqSeq += 1;
  if (catalogAbort) {
    catalogAbort.abort();
    catalogAbort = null;
  }
}

export function startCatalogRequest(): { controller: AbortController; seq: number } {
  abortInFlightCatalog();
  const controller = new AbortController();
  catalogAbort = controller;
  return { controller, seq: catalogReqSeq };
}

export function isCurrentCatalogRequest(seq: number, controller: AbortController): boolean {
  return seq === catalogReqSeq && !controller.signal.aborted;
}

export function clearCatalogAbort(controller?: AbortController): void {
  if (!controller || catalogAbort === controller) {
    catalogAbort = null;
  }
}

export function nextTasksRequestSeq(): number {
  return ++tasksReqSeq;
}

export function isCurrentTasksRequest(seq: number): boolean {
  return seq === tasksReqSeq;
}

export function nextRulesRequestSeq(): number {
  return ++rulesReqSeq;
}

export function isCurrentRulesRequest(seq: number): boolean {
  return seq === rulesReqSeq;
}

export function resetMediaCatalogStore(clearPrefs = false): void {
  abortInFlightCatalog();
  tasksReqSeq += 1;
  rulesReqSeq += 1;
  if (clearPrefs) {
    clearStoredPrefs();
  }
  state = createInitialState();
  emit();
}
