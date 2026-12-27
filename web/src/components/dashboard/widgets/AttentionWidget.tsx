import { memo, useId } from 'react';
import { ArrowRight, Check } from 'lucide-react';
import { DashboardAttentionCard } from '../DashboardAttentionCard';
import { toSafeNonNegativeInt } from '../dashboardHelpers';
import type { AttentionItem } from '../dashboardKpiHelpers';

export interface AttentionWidgetProps {
  variant: string;
  attentionItems: AttentionItem[];
  totalDrives: number;
  enabledTasks: number;
  activeIntegrations: number;
}

export const AttentionWidget = memo(function AttentionWidget({
  variant,
  attentionItems,
  totalDrives,
  enabledTasks,
  activeIntegrations,
}: AttentionWidgetProps) {
  const headingId = useId();

  if (variant !== 'compact') {
    return (
      <div className="h-full flex flex-col [&>section]:flex-1">
        <DashboardAttentionCard
          attentionItems={attentionItems}
          totalDrives={totalDrives}
          enabledTasks={enabledTasks}
          activeIntegrations={activeIntegrations}
        />
      </div>
    );
  }

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden h-full flex flex-col"
    >
      <div className="px-4 py-2.5 border-b border-border-subtle flex items-center justify-between gap-2">
        <h2 id={headingId} className="text-[12.5px] font-medium text-ink-secondary">
          需要处理
        </h2>
        {attentionItems.length > 0 ? (
          <span aria-live="polite" className="font-mono text-[11.5px] text-ink-muted tabular-nums">
            {attentionItems.length} 项
          </span>
        ) : (
          <span aria-live="polite" className="text-[11px] font-medium text-ink-success">
            状态平稳
          </span>
        )}
      </div>

      {attentionItems.length > 0 ? (
        <ul className="inset-divider-list flex-1">
          {attentionItems.map((item) => (
            <li key={item.key}>
              <button
                type="button"
                onClick={item.onAction}
                className="group w-full px-4 py-2.5 flex items-center justify-between gap-2.5 text-left hover:bg-surface-subtle/70 focus-visible:outline-offset-[-2px] transition-colors"
              >
                <span className="min-w-0 flex items-center gap-2 text-[12.5px] font-medium text-ink-primary">
                  <span
                    aria-hidden="true"
                    className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                      item.tone === 'bad'
                        ? 'bg-surface-danger-solid'
                        : item.tone === 'warn'
                          ? 'bg-surface-warning-solid'
                          : 'bg-ink-muted'
                    }`}
                  />
                  <span className="truncate">{item.title}</span>
                </span>
                <ArrowRight
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 text-ink-muted group-hover:text-ink-primary transition-colors"
                />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <div
          aria-live="polite"
          className="px-4 py-4 flex-1 flex items-center justify-between gap-3 text-xs"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <span className="inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full border border-border-default bg-surface-subtle text-ink-success">
              <Check className="h-3.5 w-3.5" aria-hidden="true" />
            </span>
            <div className="min-w-0">
              <div className="font-medium text-ink-primary truncate">当前没有需要处理的事项</div>
              <div className="text-[11px] text-ink-muted tabular-nums truncate">
                网盘 {toSafeNonNegativeInt(totalDrives)} · 启用任务{' '}
                {toSafeNonNegativeInt(enabledTasks)} · 联动{' '}
                {toSafeNonNegativeInt(activeIntegrations)} 项
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
});
