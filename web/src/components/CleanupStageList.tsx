import React from 'react';
import { Check, X } from 'lucide-react';

export interface CleanupStageItem {
  id: string;
  title: string;
  description?: string;
  badge?: string;
  checked?: boolean;
  onToggle?: (checked: boolean) => void;
  children?: React.ReactNode;
}

/**
 * Compact neutral four-stage cleanup list shared by AccountPoolTab and AccountMaintenanceModals.
 */
export function CleanupStageList({ stages }: { stages: CleanupStageItem[] }) {
  return (
    <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 divide-y divide-slate-200/80 dark:divide-zinc-800">
      {stages.map((stage) => {
        const hasToggle = typeof stage.checked === 'boolean' && typeof stage.onToggle === 'function';
        return (
          <div key={stage.id} className="px-3.5 py-2.5 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              {hasToggle ? (
                <label className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={stage.checked}
                    onChange={(e) => stage.onToggle?.(e.target.checked)}
                    className="rounded border-slate-300 dark:border-zinc-600 text-blue-600 focus:ring-blue-500"
                  />
                  <span>{stage.title}</span>
                </label>
              ) : (
                <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                  {stage.title}
                </div>
              )}
              {stage.badge && (
                <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                  {stage.badge}
                </span>
              )}
            </div>
            {stage.description && (
              <div className="text-[11px] text-slate-500 dark:text-zinc-400 leading-relaxed">
                {stage.description}
              </div>
            )}
            {stage.children && (
              <div className={hasToggle ? 'pl-5 pt-0.5 space-y-2' : 'pt-0.5 space-y-2'}>
                {stage.children}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}

/**
 * Shared step-by-step execution status rows using Lucide Check / X icons.
 */
export function CleanupStepRows({
  steps,
  errors = [],
}: {
  steps: { ok: boolean; message: string }[];
  errors?: string[];
}) {
  if (steps.length === 0 && errors.length === 0) return null;
  return (
    <div className="space-y-1 pt-1">
      {steps.map((s, idx) => (
        <div
          key={idx}
          className={`flex items-start gap-1.5 text-[11px] ${
            s.ok
              ? 'text-slate-600 dark:text-zinc-400'
              : 'text-red-600 dark:text-red-400'
          }`}
        >
          {s.ok ? (
            <Check className="h-3.5 w-3.5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
          ) : (
            <X className="h-3.5 w-3.5 shrink-0 mt-0.5 text-red-600 dark:text-red-400" />
          )}
          <span>{s.message}</span>
        </div>
      ))}
      {errors.length > 0 && (
        <div className="mt-1.5 rounded border border-red-200 dark:border-red-800/70 bg-red-50/70 dark:bg-red-950/30 p-2 space-y-1 text-[11px] text-red-700 dark:text-red-300">
          {errors.map((err, idx) => (
            <div key={`e-${idx}`} className="flex items-start gap-1.5">
              <X className="h-3.5 w-3.5 shrink-0 mt-0.5" />
              <span>{err}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
