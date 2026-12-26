import type { AccountPool } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { SizeMismatchPolicy } from '../../../types/drives';
import type { resolveDedupeWriteAccess } from '../dedupeWriteAccess';

export type DedupeWriteAccess = ReturnType<typeof resolveDedupeWriteAccess>;

export interface PoolOptionSummary {
  pool: AccountPool;
  summary: ReturnType<DedupeWriteAccess['summarizePool']>;
}

export type DedupeBooleanOptionKey =
  'merge_duplicate_dirs' | 'dedupe_identical_files' | 'clean_zero_byte_files' | 'clean_empty_dirs';

export const DEDUPE_TOGGLE_ITEMS: ReadonlyArray<{
  key: DedupeBooleanOptionKey;
  title: string;
  desc: string;
}> = [
  {
    key: 'merge_duplicate_dirs',
    title: '合并同名文件夹',
    desc: '将同名目录内容合并到同一文件夹，多余空目录移入回收站',
  },
  {
    key: 'dedupe_identical_files',
    title: '清理重复文件',
    desc: '大小与 MD5 一致时保留最新一份，其余移入回收站',
  },
  {
    key: 'clean_zero_byte_files',
    title: '清理 0 字节文件',
    desc: '自动跳过 Google Docs 和快捷方式',
  },
  {
    key: 'clean_empty_dirs',
    title: '清理空文件夹',
    desc: '移入回收站前会通过只读 SA 池再次确认云端目录为空',
  },
];

export const SIZE_MISMATCH_OPTIONS: ReadonlyArray<{
  value: SizeMismatchPolicy;
  title: string;
  desc: string;
}> = [
  {
    value: 'smart_by_type',
    title: '按文件类型保留（推荐）',
    desc: 'NFO/海报/字幕留最新且正常(非0B)，视频留体积最大',
  },
  {
    value: 'keep_newest_valid',
    title: '保留最新且正常（非 0B）',
    desc: '排除 0B 后按修改时间最新保留，同时间取体积较大',
  },
  {
    value: 'keep_largest',
    title: '保留最大份',
    desc: '保留体积最大的一份，其余移入回收站',
  },
  {
    value: 'rename_keep_all',
    title: '改名全部保留',
    desc: '最大份保持原名，其余自动重命名共存',
  },
  {
    value: 'skip',
    title: '跳过，暂不处理',
    desc: '不做修改，仅在结果中列出时间与体积差异',
  },
];

export function findActiveDedupeJob(
  activeJobs: ActiveJob[],
  driveId: string
): ActiveJob | undefined {
  return activeJobs.find((j) => j.kind === 'drive_dedupe' && j.target_id === driveId);
}

export function computeDedupeJobPercent(job: ActiveJob | undefined): number | null {
  if (!job || typeof job.total !== 'number' || !Number.isFinite(job.total) || job.total <= 0) {
    return null;
  }
  const processed =
    typeof job.processed === 'number' && Number.isFinite(job.processed) ? job.processed : 0;
  return Math.max(0, Math.min(99, Math.round((processed / job.total) * 100)));
}
