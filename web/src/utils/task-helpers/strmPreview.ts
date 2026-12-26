import type { SyncTask } from '../../types/tasks';
import {
  CD2_FULL_ENCODE_BYTES,
  encodeUrlPathPreservingSlashes,
  percentEncodeWithSet,
} from './strmUrlEncoding';

export function hasLocalMountTarget(
  task: Pick<SyncTask, 'local_mount_root' | 'folder_mappings'>
): boolean {
  if (task.local_mount_root?.trim()) {
    return true;
  }
  return (task.folder_mappings ?? []).some((mapping) => Boolean(mapping.local_mount_path?.trim()));
}

export function previewStrmLine(task: SyncTask): string {
  const sample = 'Show/Season 1/S01E01.mkv';
  const m0 = task.folder_mappings?.[0];
  const cloudDir = m0?.cloud_path || task.cloud_monitor_path || '/';
  if (task.strm_mode === 'local') {
    const overrideRoot = m0?.local_mount_path?.trim();
    const fallbackRoot = task.local_mount_root?.trim();
    const root = (overrideRoot || fallbackRoot || '/mnt/rclone/gd').replace(/[/\\]+$/, '');
    if (root.includes('\\')) {
      return `${root}\\${sample.replace(/\//g, '\\')}`;
    }
    return `${root}/${sample}`;
  }

  const normalizedCloudDir = cloudDir.replace(/\\/g, '/').replace(/\/+$/, '');
  let target = `${normalizedCloudDir === '' ? '' : normalizedCloudDir}/${sample}`;
  const strip = (task.strm_strip_prefix || '').trim().replace(/\\/g, '/');
  if (strip && target.startsWith(strip)) {
    target = target.slice(strip.length);
  }
  if (!target.startsWith('/')) {
    target = `/${target}`;
  }

  const rawBase = (task.cloud_base_url || '').trim();
  const base = (rawBase || 'http://127.0.0.1:19798').replace(/\/+$/, '');
  let suffix = (task.cloud_url_suffix || '').trim().replace(/\\/g, '/');

  if (task.cloud_link_type === 'cd2') {
    if (!suffix) {
      const schemeHost = base.replace('://', '/');
      suffix = `/static/${schemeHost}/False/`;
    }
    if (!suffix.startsWith('/')) {
      suffix = `/${suffix}`;
    }
    if (!suffix.endsWith('/')) {
      suffix = `${suffix}/`;
    }
    return `${base}${suffix}${percentEncodeWithSet(target, CD2_FULL_ENCODE_BYTES)}`;
  }

  if (task.cloud_link_type === 'alist') {
    if (!suffix || suffix === '/d/') {
      suffix = '/d';
    } else {
      suffix = suffix.replace(/\/+$/, '');
      if (suffix && !suffix.startsWith('/')) {
        suffix = `/${suffix}`;
      }
    }
    return `${base}${suffix}${encodeUrlPathPreservingSlashes(target)}`;
  }

  const cleanSuffix = suffix.replace(/\/+$/, '');
  const normSuffix = !cleanSuffix
    ? ''
    : cleanSuffix.startsWith('/')
      ? cleanSuffix
      : `/${cleanSuffix}`;
  return `${base}${normSuffix}${encodeUrlPathPreservingSlashes(target)}`;
}
