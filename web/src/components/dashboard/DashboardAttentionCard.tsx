import { useId } from 'react';
import { ArrowRight, Check } from 'lucide-react';
import { toSafeNonNegativeInt } from './dashboardHelpers';
import type { AttentionItem } from './dashboardKpiHelpers';

interface DashboardAttentionCardProps {
  attentionItems: AttentionItem[];
  totalDrives: number;
  enabledTasks: number;
  activeIntegrations: number;
}

const TONE_SR_PREFIX: Record<AttentionItem['tone'], string> = {
  bad: '异常：',
  warn: '待关注：',
  neutral: '提示：',
};

export function DashboardAttentionCard({
  attentionItems,
  totalDrives,
  enabledTasks,
  activeIntegrations,
}: DashboardAttentionCardProps) {
  const headingId = useId();

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card xl:col-span-4 rounded-2xl border border-border-default overflow-hidden flex flex-col"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between">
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
        <ul className="inset-divider-list flex-1 flex flex-col justify-center">
          {attentionItems.map((item) => (
            <li key={item.key}>
              <button
                type="button"
                onClick={item.onAction}
                className="group w-full px-4 py-3 flex items-center justify-between gap-3 text-left hover:bg-surface-subtle/70 focus-visible:outline-offset-[-2px] transition-colors duration-100"
              >
                <div className="min-w-0">
                  <div className="text-[13px] font-medium text-ink-primary flex items-center gap-2">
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
                    <span className="sr-only">{TONE_SR_PREFIX[item.tone]}</span>
                    <span className="truncate">{item.title}</span>
                  </div>
                  <div className="text-[11.5px] text-ink-muted mt-0.5 truncate" title={item.detail}>
                    {item.detail}
                  </div>
                </div>
                <ArrowRight
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 text-ink-muted group-hover:text-ink-primary group-hover:translate-x-0.5 transition-[transform,color] duration-150"
                />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <div
          aria-live="polite"
          className="sf-dot-standby flex-1 px-5 py-8 flex flex-col items-center justify-center text-center"
        >
          <span className="sf-emblem-ring relative z-10 inline-flex h-8 w-8 items-center justify-center rounded-full bg-surface-card border border-border-default text-ink-success mb-3">
            <Check className="h-4 w-4" aria-hidden="true" />
          </span>
          <div className="relative z-10 text-[13px] font-medium text-ink-primary">
            当前没有需要处理的事项
          </div>
          <div className="relative z-10 mt-1 text-xs text-ink-muted tabular-nums">
            网盘 {toSafeNonNegativeInt(totalDrives)} · 启用任务 {toSafeNonNegativeInt(enabledTasks)}{' '}
            · 联动 {toSafeNonNegativeInt(activeIntegrations)} 项
          </div>
        </div>
      )}
    </section>
  );
}
