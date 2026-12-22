import { Check, X } from 'lucide-react';
import type { DriveAdminCheckItem } from '../../../types/accounts';
import { getDriveCheckBadgeTone } from './saAuthHelpers';

const TONE_CLASS_MAP = {
  error: 'bg-surface-danger text-ink-danger',
  warning: 'bg-surface-warning text-ink-warning',
  ok: 'bg-surface-success text-ink-success',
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
