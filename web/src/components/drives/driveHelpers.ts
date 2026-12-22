import type { DriveDedupeOptions } from '../../types/drives';
import {
  computeJobElapsedSec,
  formatBytes as formatBytesBase,
  formatElapsed,
  formatEpoch,
} from '../../utils/format';

export function formatBytes(bytes: number): string {
  return formatBytesBase(bytes, { style: 'fixed2' });
}

export { formatEpoch, formatElapsed };
export { computeJobElapsedSec as jobElapsedSec };

export const DEFAULT_DEDUPE_OPTS: DriveDedupeOptions = {
  dry_run: true,
  path_prefix: '',
  merge_duplicate_dirs: true,
  dedupe_identical_files: true,
  size_mismatch_policy: 'smart_by_type',
  clean_zero_byte_files: true,
  clean_empty_dirs: true,
  write_pool_id: '',
  concurrency: 0,
};
