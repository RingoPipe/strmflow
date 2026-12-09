const MODE_BADGE_MAP: Record<string, { label: string; cls: string }> = {
  RealtimeWebhook: {
    label: 'GD 实时推送',
    cls: 'bg-emerald-50 dark:bg-emerald-950/60 text-emerald-700 dark:text-emerald-400 border-emerald-200/70 dark:border-emerald-900',
  },
  ScheduledIncremental: {
    label: '定时增量',
    cls: 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700',
  },
  WebhookFallbackPoll: {
    label: '定时轮询',
    cls: 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700',
  },
  full_tree: {
    label: '目录树全量',
    cls: 'bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-400 border-blue-200/70 dark:border-blue-900',
  },
  full_local: {
    label: '本地全量',
    cls: 'bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-400 border-indigo-200/70 dark:border-indigo-900',
  },
  delete_approved: {
    label: '熔断放行',
    cls: 'bg-amber-50 dark:bg-amber-950/60 text-amber-700 dark:text-amber-300 border-amber-200/70 dark:border-amber-900',
  },
};

const DEFAULT_BADGE_CLS =
  'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 border-slate-200 dark:border-zinc-700';

export function ExecutionModeBadge({ mode, dryRun }: { mode: string; dryRun?: boolean }) {
  const info = MODE_BADGE_MAP[mode] || {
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
