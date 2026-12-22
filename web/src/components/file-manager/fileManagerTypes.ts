import type { FmEntry, FmStorageMedium, SyncTask } from '../../types';

export interface PaneLocation {
  mediumId: string;
  medium: 'local' | 'gdrive';
  driveId: string;
  path: string;
  folderId: string;
  readOnly: boolean;
}

export interface FmDragPayload {
  srcPaneId: string;
  srcMedium: 'local' | 'gdrive';
  srcDriveId: string;
  srcPath: string;
  srcReadOnly: boolean;
  items: { id: string; name: string; path: string; is_dir: boolean }[];
}

export interface ContextMenuState {
  x: number;
  y: number;
  kind: 'item' | 'blank';
  targetEntry?: FmEntry;
}

export type SortKey = 'name' | 'size' | 'modified_time';

export { formatUnixTime } from '../../utils/format';

export { resolveDropAction } from '../../utils/fileManagerHelpers';

export interface FilePaneProps {
  paneId: string;
  paneLabel?: string;
  isActivePane: boolean;
  onActivatePane: () => void;
  media: FmStorageMedium[];
  tasks: SyncTask[];
  initialMediumId: string;
  compact: boolean;
  peerLocation: PaneLocation | null;
  dragPayload: FmDragPayload | null;
  onDragPayloadChange: (p: FmDragPayload | null) => void;
  reloadSignal: number;
  onLocationChange: (loc: PaneLocation | null) => void;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
  onOpenAddRoot?: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}
