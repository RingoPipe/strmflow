import type {
  MediaCatalogEntryDetail,
  MediaCatalogListResp,
  MediaMigrationRule,
} from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';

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

export interface StoredPrefs {
  srcTaskId?: string;
  dstTaskId?: string;
  subTab?: MediaMigrationSubTab;
  filter?: MediaMigrationStatusFilter;
  density?: PosterWallDensity;
}
