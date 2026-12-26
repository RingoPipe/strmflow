import type { DuplicateSiblingGroup } from '../../../types/drives';

export type DuplicateNodeItem = DuplicateSiblingGroup['nodes'][number];

export interface ConflictBadge {
  label: string;
  cls: string;
}

export function getConflictBadge(
  conflictKind: DuplicateSiblingGroup['conflict_kind']
): ConflictBadge {
  if (conflictKind === 'dir_duplicate') {
    return {
      label: '同名目录',
      cls: 'border border-border-default bg-surface-subtle text-ink-secondary',
    };
  }
  if (conflictKind === 'file_size_mismatch') {
    return {
      label: '大小不同',
      cls: 'bg-surface-danger text-ink-danger',
    };
  }
  if (conflictKind === 'file_has_zero_byte') {
    return {
      label: '含0B空文件',
      cls: 'bg-surface-warning text-ink-warning',
    };
  }
  return {
    label: '内容一致',
    cls: 'bg-surface-success text-ink-success',
  };
}

export function resolveGroupNodes(group: DuplicateSiblingGroup): DuplicateNodeItem[] {
  if (Array.isArray(group.nodes) && group.nodes.length > 0) {
    return group.nodes;
  }
  const ids = Array.isArray(group.node_ids) ? group.node_ids : [];
  return ids.map((id) => ({
    id,
    size: 0,
    md5_checksum: '',
    modified_time: 0,
    mime_type: '',
    child_count: 0,
  }));
}

export function getDriveNodeUrl(nodeId: string, isDir: boolean): string {
  const encodedId = encodeURIComponent(nodeId || '');
  return isDir
    ? `https://drive.google.com/drive/folders/${encodedId}`
    : `https://drive.google.com/file/d/${encodedId}/view`;
}
