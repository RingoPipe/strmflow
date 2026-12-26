import React, { useId } from 'react';
import { Check, X } from 'lucide-react';

export interface CleanupStageItem {
  id: string;
  title: string;
  description?: string;
  badge?: string;
  checked?: boolean;
  disabled?: boolean;
  onToggle?: (checked: boolean) => void;
  children?: React.ReactNode;
}

export interface CleanupStageListProps {
  stages: CleanupStageItem[];
}

export interface CleanupStepItem {
  ok: boolean;
  message: string;
}

export interface CleanupStepRowsProps {
  steps: CleanupStepItem[];
  errors?: string[];
}

/**
 * Compact neutral four-stage cleanup list shared by AccountPoolTab and AccountMaintenanceModals.
 */
export function CleanupStageList({ stages }: CleanupStageListProps) {
  const listId = useId();

  return (
    <ol className="rounded-lg border border-border-default bg-surface-card divide-y divide-border-subtle list-none m-0 p-0">
      {stages.map((stage) => {
        const hasToggle =
          typeof stage.checked === 'boolean' && typeof stage.onToggle === 'function';
        const descId = stage.description ? `${listId}-${stage.id}-desc` : undefined;
        return (
          <li key={stage.id} className="px-3.5 py-2.5 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              {hasToggle ? (
                <label
                  className={`flex items-center gap-2 min-h-[44px] lg:min-h-6 text-xs font-semibold text-ink-primary select-none ${
                    stage.disabled ? 'cursor-not-allowed opacity-55' : 'cursor-pointer'
                  }`}
                >
                  <input
                    type="checkbox"
                    checked={stage.checked}
                    disabled={stage.disabled}
                    aria-describedby={descId}
                    onChange={(e) => {
                      if (!stage.disabled) {
                        stage.onToggle?.(e.target.checked);
                      }
                    }}
                    className="h-4 w-4 shrink-0 rounded border-control-border accent-emerald-600 dark:accent-emerald-400 disabled:cursor-not-allowed disabled:opacity-50"
                  />
                  <span>{stage.title}</span>
                </label>
              ) : (
                <div className="text-xs font-semibold text-ink-primary">{stage.title}</div>
              )}
              {stage.badge && <span className="text-[11px] text-ink-muted">{stage.badge}</span>}
            </div>
            {stage.description && (
              <div id={descId} className="text-[11px] text-ink-muted leading-relaxed">
                {stage.description}
              </div>
            )}
            {stage.children && (
              <div className={hasToggle ? 'pl-5 pt-0.5 space-y-2' : 'pt-0.5 space-y-2'}>
                {stage.children}
              </div>
            )}
          </li>
        );
      })}
    </ol>
  );
}

/**
 * Shared step-by-step execution status rows using Lucide Check / X icons.
 */
export function CleanupStepRows({ steps, errors = [] }: CleanupStepRowsProps) {
  if (steps.length === 0 && errors.length === 0) return null;
  return (
    <div className="space-y-1 pt-1">
      {steps.length > 0 && (
        <ul className="space-y-1 list-none m-0 p-0">
          {steps.map((s, idx) => (
            <li
              key={`${idx}-${s.ok ? 'ok' : 'err'}-${s.message}`}
              className={`flex items-start gap-1.5 text-[11px] ${
                s.ok ? 'text-ink-muted' : 'text-ink-danger'
              }`}
            >
              {s.ok ? (
                <Check
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 mt-0.5 text-ink-success"
                />
              ) : (
                <X aria-hidden="true" className="h-3.5 w-3.5 shrink-0 mt-0.5 text-ink-danger" />
              )}
              <span className="sr-only">{s.ok ? '成功：' : '失败：'}</span>
              <span>{s.message}</span>
            </li>
          ))}
        </ul>
      )}
      {errors.length > 0 && (
        <div
          role="alert"
          className="mt-1.5 rounded border border-border-danger bg-surface-danger/70 p-2 text-[11px] text-ink-danger"
        >
          <ul className="space-y-1 list-none m-0 p-0">
            {errors.map((err, idx) => (
              <li key={`e-${idx}-${err}`} className="flex items-start gap-1.5">
                <X aria-hidden="true" className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                <span>{err}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
