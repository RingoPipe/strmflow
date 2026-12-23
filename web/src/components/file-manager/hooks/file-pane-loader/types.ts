import type { FmEntry, FmStorageMedium } from '../../../../types/filemanager';
import type { PaneLocation } from '../../fileManagerTypes';

export type FilePaneSearchMode = 'local' | 'global';

export interface GlobalSearchResults {
  query: string;
  truncated: boolean;
  entries: FmEntry[];
}

export interface LoadDirectoryOptions {
  path?: string;
  folderId?: string;
  live?: boolean;
}

export interface UseFilePaneLoaderParams {
  activeMedium: FmStorageMedium | null;
  reloadSignal: number;
  kindFilter: string;
  onLocationChange: (loc: PaneLocation | null) => void;
  onMediaChanged: () => Promise<void>;
  onResetSelection: () => void;
}
