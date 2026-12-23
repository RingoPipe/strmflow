import type { FmPreviewResp } from '../../../../types/filemanager';

export function canSavePreviewContent(
  data: FmPreviewResp | null,
  readOnly: boolean,
  content: string
): boolean {
  return Boolean(data?.editable && !readOnly && content !== data.content);
}

export function getPreviewSkeletonLines(ext: string): number {
  return ext === '.strm' ? 5 : 10;
}

export function getTextPreviewRows(ext: string): number {
  return ext === '.strm' ? 6 : 16;
}

export function formatImageExtLabel(ext: string): string {
  return `${ext.toUpperCase().replace('.', '')} 图片`;
}

export function getStrmBannerToneClass(strmTargetExists?: boolean | null): string {
  if (strmTargetExists === true) {
    return 'border-border-success bg-surface-success/70 text-ink-success';
  }
  if (strmTargetExists === false) {
    return 'border-border-warning bg-surface-warning/70 text-ink-warning';
  }
  return 'border-border-default bg-surface-subtle text-slate-600 dark:text-zinc-300';
}
