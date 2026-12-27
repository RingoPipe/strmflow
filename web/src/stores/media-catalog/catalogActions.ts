import { isAbortError, isUnauthorizedError } from '../../api/client';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { tasksApi } from '../../api/tasks';
import { notify } from '../toastStore';
import type {
  MediaCatalogCard,
  MediaCatalogEntryDetail,
  MediaCatalogListResp,
} from '../../types/mediaCatalog';
import { writeStoredPrefs } from './prefs';
import {
  abortInFlightCatalog,
  clearCatalogAbort,
  getMediaCatalogState,
  isCurrentCatalogRequest,
  isCurrentTasksRequest,
  nextTasksRequestSeq,
  setMediaCatalogState,
  startCatalogRequest,
} from './state';
import type {
  MediaCatalogStoreState,
  MediaMigrationStatusFilter,
  MediaMigrationSubTab,
  PosterWallDensity,
} from './types';

const MAX_CACHED_DETAILS = 200;

export async function ensureMediaMigrationTasks(force = false): Promise<void> {
  const current = getMediaCatalogState();
  if (current.tasksLoaded && !force && current.tasks.length > 0) {
    if (
      current.srcTaskId &&
      !current.catalogByTaskId[current.srcTaskId] &&
      !current.loadingTaskId
    ) {
      await loadMediaCatalog(current.srcTaskId, false);
    }
    return;
  }
  const seq = nextTasksRequestSeq();
  try {
    const list = await tasksApi.listTasks();
    if (!isCurrentTasksRequest(seq)) {
      return;
    }
    const latest = getMediaCatalogState();
    const validIds = new Set(list.map((t) => t.id));
    const nextSrc =
      latest.srcTaskId && validIds.has(latest.srcTaskId) ? latest.srcTaskId : (list[0]?.id ?? '');
    const nextDst =
      latest.dstTaskId && validIds.has(latest.dstTaskId) && latest.dstTaskId !== nextSrc
        ? latest.dstTaskId
        : (list.find((t) => t.id !== nextSrc)?.id ?? '');

    setMediaCatalogState((prev) => {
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

    if (nextSrc && !getMediaCatalogState().catalogByTaskId[nextSrc]) {
      await loadMediaCatalog(nextSrc, false);
    }
  } catch (err) {
    if (!isCurrentTasksRequest(seq) || isAbortError(err) || isUnauthorizedError(err)) {
      return;
    }
    notify('error', err instanceof Error ? err.message : '加载同步任务失败');
  }
}

export async function loadMediaCatalog(taskId: string, forceRefresh = false): Promise<void> {
  if (!taskId) return;
  const current = getMediaCatalogState();
  if (!forceRefresh && current.catalogByTaskId[taskId]) {
    if (current.loadingTaskId !== null) {
      abortInFlightCatalog();
      setMediaCatalogState((prev) => ({ ...prev, loadingTaskId: null }));
    }
    return;
  }

  const { controller, seq } = startCatalogRequest();

  setMediaCatalogState((prev) => ({ ...prev, loadingTaskId: taskId }));

  try {
    const resp = await mediaCatalogApi.listEntries(taskId, forceRefresh, {
      signal: controller.signal,
    });
    if (!isCurrentCatalogRequest(seq, controller)) {
      return;
    }
    clearCatalogAbort(controller);
    setMediaCatalogState((prev) => ({
      ...prev,
      catalogByTaskId: {
        ...prev.catalogByTaskId,
        [taskId]: resp,
      },
      loadingTaskId: prev.loadingTaskId === taskId ? null : prev.loadingTaskId,
      posterBust: forceRefresh ? Date.now() : prev.posterBust,
    }));
  } catch (err) {
    if (!isCurrentCatalogRequest(seq, controller)) {
      return;
    }
    clearCatalogAbort(controller);
    setMediaCatalogState((prev) => ({
      ...prev,
      loadingTaskId: prev.loadingTaskId === taskId ? null : prev.loadingTaskId,
    }));
    if (isAbortError(err) || isUnauthorizedError(err)) {
      return;
    }
    notify('error', err instanceof Error ? err.message : '扫描媒体条目失败');
  }
}

export async function pollMediaCatalog(taskId: string): Promise<MediaCatalogListResp | null> {
  if (!taskId) return null;
  const current = getMediaCatalogState();
  if (current.srcTaskId !== taskId || current.loadingTaskId === taskId) {
    return null;
  }
  const { controller, seq } = startCatalogRequest();
  try {
    const resp = await mediaCatalogApi.listEntries(taskId, false, {
      signal: controller.signal,
    });
    if (!isCurrentCatalogRequest(seq, controller) || getMediaCatalogState().srcTaskId !== taskId) {
      return null;
    }
    clearCatalogAbort(controller);
    setMediaCatalogState((prev) => {
      const prevItems = prev.catalogByTaskId[taskId]?.items ?? [];
      const prevByFolder = new Map(prevItems.map((it) => [it.folder_id, it]));
      let nextDetails = prev.detailByKey;
      let detailsDirty = false;
      for (const nextCard of resp.items) {
        const oldCard = prevByFolder.get(nextCard.folder_id);
        const changed =
          !oldCard ||
          oldCard.tmdb_id !== nextCard.tmdb_id ||
          oldCard.bangumi_id !== nextCard.bangumi_id ||
          oldCard.grouping_mode !== nextCard.grouping_mode ||
          oldCard.expected_episodes !== nextCard.expected_episodes ||
          oldCard.any_season_ended !== nextCard.any_season_ended ||
          oldCard.series_ended !== nextCard.series_ended;
        const dkey = `${taskId}:${nextCard.folder_id}`;
        if (changed && dkey in nextDetails) {
          if (!detailsDirty) {
            nextDetails = { ...nextDetails };
            detailsDirty = true;
          }
          delete nextDetails[dkey];
        }
      }
      return {
        ...prev,
        catalogByTaskId: {
          ...prev.catalogByTaskId,
          [taskId]: resp,
        },
        detailByKey: nextDetails,
      };
    });
    return resp;
  } catch (err) {
    if (isCurrentCatalogRequest(seq, controller)) {
      clearCatalogAbort(controller);
    }
    if (isAbortError(err) || isUnauthorizedError(err)) {
      return null;
    }
    return null;
  }
}

export function updateCatalogCardInStore(taskId: string, updatedCard: MediaCatalogCard): void {
  if (!taskId || !updatedCard?.folder_id) return;
  setMediaCatalogState((prev) => {
    const existing = prev.catalogByTaskId[taskId];
    if (!existing) return prev;
    let replaced = false;
    const nextItems = existing.items.map((item) => {
      if (item.folder_id !== updatedCard.folder_id) return item;
      replaced = true;
      return updatedCard;
    });
    if (!replaced) return prev;
    return {
      ...prev,
      catalogByTaskId: {
        ...prev.catalogByTaskId,
        [taskId]: {
          ...existing,
          items: nextItems,
        },
      },
    };
  });
}

export function selectMediaSrcTask(nextTaskId: string): void {
  if (nextTaskId === getMediaCatalogState().srcTaskId) return;
  abortInFlightCatalog();
  setMediaCatalogState((prev) => {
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
  if (nextTaskId && !getMediaCatalogState().catalogByTaskId[nextTaskId]) {
    void loadMediaCatalog(nextTaskId, false);
  }
}

export function selectMediaDstTask(nextDstId: string): void {
  if (nextDstId === getMediaCatalogState().dstTaskId) return;
  setMediaCatalogState((prev) => {
    const updated = { ...prev, dstTaskId: nextDstId };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaSubTab(subTab: MediaMigrationSubTab): void {
  if (subTab === getMediaCatalogState().subTab) return;
  setMediaCatalogState((prev) => {
    const updated = { ...prev, subTab };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaFilter(filter: MediaMigrationStatusFilter): void {
  if (filter === getMediaCatalogState().filter) return;
  setMediaCatalogState((prev) => {
    const updated = { ...prev, filter };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setPosterWallDensity(density: PosterWallDensity): void {
  if (density === getMediaCatalogState().density) return;
  setMediaCatalogState((prev) => {
    const updated = { ...prev, density };
    writeStoredPrefs(updated);
    return updated;
  });
}

export function setMediaSearch(search: string): void {
  if (search === getMediaCatalogState().search) return;
  setMediaCatalogState((prev) => ({ ...prev, search }));
}

export function cacheMediaEntryDetail(
  taskId: string,
  folderId: string,
  detail: MediaCatalogEntryDetail
): void {
  const key = `${taskId}:${folderId}`;
  setMediaCatalogState((prev) => {
    const nextDetailByKey: Record<string, MediaCatalogEntryDetail> = {
      ...prev.detailByKey,
      [key]: detail,
    };
    const keys = Object.keys(nextDetailByKey);
    if (keys.length > MAX_CACHED_DETAILS) {
      const overflow = keys.length - MAX_CACHED_DETAILS;
      for (let i = 0; i < overflow; i += 1) {
        delete nextDetailByKey[keys[i]];
      }
    }
    return {
      ...prev,
      detailByKey: nextDetailByKey,
    };
  });
}

export function invalidateMediaTaskCache(taskId: string): void {
  if (!taskId) return;
  setMediaCatalogState((prev) => {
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
