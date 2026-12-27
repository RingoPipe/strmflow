import { useSyncExternalStore } from 'react';
import { registerSessionResetHandler } from './sessionResetRegistry';
import {
  getMediaCatalogState,
  resetMediaCatalogStore,
  subscribeMediaCatalog,
} from './media-catalog/state';
import type { MediaCatalogStoreState } from './media-catalog/types';

export type {
  MediaCatalogStoreState,
  MediaMigrationStatusFilter,
  MediaMigrationSubTab,
  PosterWallDensity,
} from './media-catalog/types';
export {
  cacheMediaEntryDetail,
  ensureMediaMigrationTasks,
  invalidateMediaTaskCache,
  loadMediaCatalog,
  pollMediaCatalog,
  selectMediaDstTask,
  selectMediaSrcTask,
  setMediaFilter,
  setMediaSearch,
  setMediaSubTab,
  setPosterWallDensity,
  updateCatalogCardInStore,
} from './media-catalog/catalogActions';
export { loadMediaMigrationRules, setMediaMigrationRules } from './media-catalog/rulesActions';
export { getMediaCatalogState, resetMediaCatalogStore } from './media-catalog/state';

export function useMediaCatalogStore(): MediaCatalogStoreState {
  return useSyncExternalStore(subscribeMediaCatalog, getMediaCatalogState, getMediaCatalogState);
}

registerSessionResetHandler(() => resetMediaCatalogStore(false));
