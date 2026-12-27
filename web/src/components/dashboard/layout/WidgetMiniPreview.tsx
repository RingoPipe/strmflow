import type { DashboardWidgetType } from '../../../types/dashboardLayout';

interface WidgetMiniPreviewProps {
  type: DashboardWidgetType;
}

export function WidgetMiniPreview({ type }: WidgetMiniPreviewProps) {
  return (
    <div
      aria-hidden="true"
      className="h-[58px] w-full rounded-lg border border-border-subtle bg-surface-canvas p-2 overflow-hidden flex flex-col justify-between select-none"
    >
      {type === 'hero' && (
        <>
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1">
              <span className="h-1.5 w-1.5 rounded-full bg-surface-success-solid" />
              <span className="h-1.5 w-12 rounded-full bg-ink-muted/40" />
            </span>
            <span className="h-1.5 w-7 rounded-full bg-ink-muted/25" />
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            <div className="space-y-1">
              <div className="h-2.5 w-8 rounded bg-ink-primary/70" />
              <div className="h-1 w-10 rounded bg-ink-muted/30" />
            </div>
            <div className="space-y-1">
              <div className="h-2.5 w-9 rounded bg-surface-success-solid/75" />
              <div className="h-1 w-9 rounded bg-ink-muted/30" />
            </div>
            <div className="space-y-1">
              <div className="h-2.5 w-7 rounded bg-ink-primary/70" />
              <div className="h-1 w-10 rounded bg-ink-muted/30" />
            </div>
          </div>
        </>
      )}

      {type === 'attention' && (
        <>
          <div className="flex items-center justify-between">
            <span className="h-1.5 w-9 rounded bg-ink-muted/45" />
            <span className="h-1.5 w-6 rounded bg-surface-success-solid/65" />
          </div>
          <div className="flex-1 flex flex-col items-center justify-center gap-1">
            <span className="h-3.5 w-3.5 rounded-full border border-border-default bg-surface-card flex items-center justify-center">
              <span className="h-1.5 w-1.5 rounded-full bg-surface-success-solid" />
            </span>
            <span className="h-1.5 w-16 rounded bg-ink-muted/35" />
          </div>
        </>
      )}

      {type === 'active-jobs' && (
        <div className="space-y-1.5 my-auto">
          <div className="flex items-center justify-between">
            <span className="h-1.5 w-14 rounded bg-ink-primary/60" />
            <span className="h-1.5 w-6 rounded bg-ink-muted/35" />
          </div>
          <div className="h-1.5 w-full rounded-full bg-surface-subtle overflow-hidden">
            <div className="h-full w-2/3 rounded-full bg-surface-success-solid" />
          </div>
          <div className="flex items-center justify-between">
            <span className="h-1 w-10 rounded bg-ink-muted/30" />
            <span className="h-1 w-7 rounded bg-ink-muted/30" />
          </div>
        </div>
      )}

      {type === 'posters' && (
        <>
          <div className="flex items-center justify-between">
            <span className="h-1.5 w-10 rounded bg-ink-primary/50" />
            <span className="flex gap-1">
              <span className="h-1.5 w-4 rounded bg-ink-muted/35" />
              <span className="h-1.5 w-4 rounded bg-ink-muted/20" />
            </span>
          </div>
          <div className="grid grid-cols-5 gap-1">
            {[0, 1, 2, 3, 4].map((idx) => (
              <div
                key={idx}
                className="h-7 rounded-[3px] border border-border-subtle bg-surface-subtle"
              />
            ))}
          </div>
        </>
      )}

      {(type === 'recent-added' || type === 'recent-deleted' || type === 'activity-merged') && (
        <>
          <div className="flex items-center justify-between">
            <span className="h-1.5 w-12 rounded bg-ink-primary/55" />
            {type === 'activity-merged' && (
              <span className="flex gap-0.5">
                <span className="h-1.5 w-3 rounded bg-ink-primary/45" />
                <span className="h-1.5 w-3 rounded bg-ink-muted/25" />
              </span>
            )}
          </div>
          <div className="space-y-1.5">
            {[0, 1].map((idx) => (
              <div key={idx} className="flex items-center justify-between gap-2">
                <div className="space-y-0.5 flex-1">
                  <div className="h-1.5 w-3/4 rounded bg-ink-primary/45" />
                  <div className="h-1 w-1/2 rounded bg-ink-muted/25" />
                </div>
                <span
                  className={`h-3 w-3 rounded ${
                    type === 'recent-deleted'
                      ? 'bg-surface-danger border border-border-danger'
                      : idx === 1 && type === 'activity-merged'
                        ? 'bg-surface-danger border border-border-danger'
                        : 'bg-surface-success border border-border-success'
                  }`}
                />
              </div>
            ))}
          </div>
        </>
      )}

      {type === 'drive-channels' && (
        <div className="space-y-2 my-auto">
          <div className="h-2 w-full rounded-full overflow-hidden flex gap-0.5">
            <span className="h-full w-2/5 bg-emerald-600/80 dark:bg-emerald-400/80" />
            <span className="h-full w-1/3 bg-zinc-600/70 dark:bg-zinc-400/70" />
            <span className="h-full flex-1 bg-zinc-400/50 dark:bg-zinc-600/70" />
          </div>
          <div className="space-y-1">
            <div className="flex items-center justify-between">
              <span className="h-1.5 w-12 rounded bg-ink-primary/45" />
              <span className="h-1.5 w-6 rounded bg-ink-muted/35" />
            </div>
            <div className="flex items-center justify-between">
              <span className="h-1.5 w-10 rounded bg-ink-primary/35" />
              <span className="h-1.5 w-5 rounded bg-ink-muted/30" />
            </div>
          </div>
        </div>
      )}

      {type === 'pool-health' && (
        <div className="flex items-center gap-2.5 my-auto">
          <span className="h-8 w-8 rounded-full border-[3px] border-emerald-600/75 dark:border-emerald-400/75 border-r-border-default shrink-0" />
          <div className="flex-1 space-y-1.5">
            <div className="h-2 w-10 rounded bg-ink-primary/65" />
            <div className="grid grid-cols-3 gap-1">
              <span className="h-2 rounded bg-surface-subtle" />
              <span className="h-2 rounded bg-surface-subtle" />
              <span className="h-2 rounded bg-surface-subtle" />
            </div>
          </div>
        </div>
      )}

      {type === 'sync-batches' && (
        <div className="space-y-2 my-auto">
          <div className="flex items-end justify-between gap-2">
            <span className="h-2 w-10 rounded bg-ink-primary/55" />
            <span className="flex items-end gap-[2px] h-4">
              {[40, 80, 55, 100, 30, 70, 50].map((h, idx) => (
                <span
                  key={idx}
                  className={`w-[2.5px] rounded-[1px] ${
                    idx === 3 ? 'bg-surface-success-solid' : 'bg-ink-secondary/60'
                  }`}
                  style={{ height: `${h}%` }}
                />
              ))}
            </span>
          </div>
          <div className="h-2 w-full rounded bg-surface-subtle" />
        </div>
      )}

      {type === 'mount-probe' && (
        <div className="space-y-1.5 my-auto">
          {[0, 1].map((idx) => (
            <div key={idx} className="flex items-center justify-between">
              <span className="flex items-center gap-1.5">
                <span className="h-1.5 w-1.5 rounded-full bg-surface-success-solid" />
                <span className="h-1.5 w-12 rounded bg-ink-primary/45" />
              </span>
              <span className="h-1.5 w-5 rounded bg-ink-muted/35" />
            </div>
          ))}
          <div className="grid grid-cols-4 gap-1 pt-0.5">
            {[0, 1, 2, 3].map((idx) => (
              <span key={idx} className="h-2 rounded bg-surface-subtle" />
            ))}
          </div>
        </div>
      )}

      {type === 'quick-actions' && (
        <div className="grid grid-cols-2 gap-1.5 my-auto">
          <span className="h-4 rounded border border-border-success bg-surface-success" />
          <span className="h-4 rounded border border-border-subtle bg-surface-subtle" />
          <span className="h-4 rounded border border-border-subtle bg-surface-subtle" />
          <span className="h-4 rounded border border-border-subtle bg-surface-subtle" />
        </div>
      )}
    </div>
  );
}
