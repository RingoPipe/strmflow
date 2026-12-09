import { Check, X } from 'lucide-react';
import type { DriveAdminCheckItem } from '../../../types';
import { getDriveCheckBadgeTone } from './saAuthHelpers';

const TONE_CLASS_MAP = {
  error: 'bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300',
  warning: 'bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300',
  ok: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300',
} as const;

export function DriveCheckStatusBadge({ check }: { check: DriveAdminCheckItem }) {
  const tone = getDriveCheckBadgeTone(check);

  return (
    <span
      className={`inline-flex items-center gap-1 text-[10px] font-mono px-1.5 py-0.5 rounded ${TONE_CLASS_MAP[tone]}`}
    >
      {check.error ? (
        '检测失败'
      ) : check.can_manage_members ? (
        <>
          <span>管理员</span>
          <Check className="h-3.5 w-3.5 shrink-0" />
          <span>· {check.total_members}/600</span>
        </>
      ) : (
        <>
          <span>非管理员</span>
          <X className="h-3.5 w-3.5 shrink-0" />
        </>
      )}
    </span>
  );
}
