import type { StatusTone } from './PrecisionPrimitives';

export interface CapsuleSegment {
  key: string;
  percent: number;
  tone: StatusTone;
}

const CAPSULE_TONE_CLS: Record<StatusTone, string> = {
  good: 'bg-indicator-good',
  warn: 'bg-indicator-warn',
  bad: 'bg-indicator-bad',
  neutral: 'bg-indicator-neutral',
};

export interface CapsuleBarProps {
  segments: CapsuleSegment[];
  title?: string;
  className?: string;
}

export function CapsuleBar({ segments, title, className = 'w-12 sm:w-[88px]' }: CapsuleBarProps) {
  const visible = segments.filter((seg) => Number.isFinite(seg.percent) && seg.percent > 0);
  return (
    <span
      title={title}
      role={title ? 'img' : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
      className={`inline-flex items-center gap-[2px] h-[5px] rounded-full bg-surface-subtle overflow-hidden ${className}`.trim()}
    >
      {visible.map((seg) => (
        <span
          key={seg.key}
          className={`h-full rounded-full transition-[width] duration-300 ease-[var(--ease-out-expo)] ${CAPSULE_TONE_CLS[seg.tone]}`}
          style={{ width: `${Math.max(4, Math.min(100, seg.percent))}%` }}
        />
      ))}
    </span>
  );
}
