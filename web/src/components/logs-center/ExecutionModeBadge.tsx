import { EXECUTION_MODE_BADGE_MAP } from './logsCenterHelpers';

const DEFAULT_BADGE_CLS =
  'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700';

export function ExecutionModeBadge({ mode, dryRun }: { mode: string; dryRun?: boolean }) {
  const info = EXECUTION_MODE_BADGE_MAP[mode] || {
    label: mode,
    cls: DEFAULT_BADGE_CLS,
  };
  return (
    <span className="inline-flex items-center gap-1.5">
      <span
        className={`rounded-md border px-2 py-0.5 text-[11.5px] font-medium whitespace-nowrap ${info.cls}`}
      >
        {info.label}
      </span>
      {dryRun && (
        <span className="rounded-md bg-amber-100 dark:bg-amber-950 px-1.5 py-0.5 text-[11px] text-amber-700 dark:text-amber-300">
          演练
        </span>
      )}
    </span>
  );
}
