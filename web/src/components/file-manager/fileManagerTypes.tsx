import React from 'react';
import {
  File,
  FileCode2,
  FileText,
  Film,
  Folder,
  Image as ImageIcon,
  Subtitles,
} from 'lucide-react';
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
  triggerEl?: HTMLElement | null;
}

export type SortKey = 'name' | 'size' | 'modified_time';

export function formatUnixTime(ts: number): string {
  if (!ts || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function EntryIcon({ kind, isDir }: { kind: string; isDir: boolean }) {
  if (isDir || kind === 'dir') {
    return <Folder className="h-4 w-4 text-amber-500 shrink-0" />;
  }
  switch (kind) {
    case 'video':
      return <Film className="h-4 w-4 text-indigo-500 shrink-0" />;
    case 'strm':
      return <FileCode2 className="h-4 w-4 text-emerald-500 shrink-0" />;
    case 'subtitle':
      return <Subtitles className="h-4 w-4 text-cyan-500 shrink-0" />;
    case 'image':
      return <ImageIcon className="h-4 w-4 text-pink-500 shrink-0" />;
    case 'text':
      return <FileText className="h-4 w-4 text-slate-500 dark:text-zinc-400 shrink-0" />;
    default:
      return <File className="h-4 w-4 text-slate-400 dark:text-zinc-500 shrink-0" />;
  }
}

export function resolveDropAction(
  drag: FmDragPayload,
  dstMedium: 'local' | 'gdrive',
  dstDriveId: string,
  ev: { ctrlKey: boolean; altKey: boolean; metaKey: boolean; shiftKey: boolean }
): { action: 'copy' | 'move'; sameStore: boolean } {
  const sameStore = drag.srcMedium === dstMedium && drag.srcDriveId === dstDriveId;
  if (drag.srcReadOnly) {
    return { action: 'copy', sameStore };
  }
  if (sameStore) {
    const copyMod = ev.ctrlKey || ev.altKey || ev.metaKey;
    return { action: copyMod ? 'copy' : 'move', sameStore };
  }
  // Cross-medium or cross-drive defaults to safe copy; Shift switches to move
  return { action: ev.shiftKey ? 'move' : 'copy', sameStore };
}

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
