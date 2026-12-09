export interface DropActionSource {
  srcMedium: 'local' | 'gdrive';
  srcDriveId: string;
  srcReadOnly: boolean;
}

export interface DropActionModifiers {
  ctrlKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
}

export function resolveDropAction(
  drag: DropActionSource,
  dstMedium: 'local' | 'gdrive',
  dstDriveId: string,
  ev: DropActionModifiers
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
