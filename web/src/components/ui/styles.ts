export const inputCls =
  'w-full h-9 max-lg:h-11 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card/95 px-3 text-[13.5px] leading-normal text-ink-primary placeholder:text-ink-subtle shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-400 transition-all duration-150';

export const textareaCls =
  'w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card/95 p-3 text-[13.5px] leading-relaxed text-ink-primary placeholder:text-ink-subtle shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-400 transition-all duration-150';

export const selectCls =
  'w-full h-9 max-lg:h-11 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card/95 px-3 text-[13.5px] leading-normal text-ink-primary shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-400 transition-all duration-150';

export const selectInlineCls =
  'h-9 max-lg:h-11 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card/95 px-3 text-[13.5px] leading-normal text-ink-primary shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus:border-blue-600 dark:focus:border-blue-400 transition-all duration-150 shrink-0';

export const btnPrimaryCls =
  'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg bg-surface-accent hover:bg-surface-accent-hover active:scale-[0.98] disabled:opacity-50 disabled:cursor-not-allowed disabled:active:scale-100 px-3.5 text-[13px] leading-none font-medium text-white shadow-sm shadow-blue-600/15 dark:shadow-none hover:shadow transition-all duration-150 shrink-0';

export const btnSecondaryCls =
  'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-control-border bg-surface-card hover:bg-surface-subtle hover:border-control-border-hover active:scale-[0.98] disabled:opacity-50 disabled:cursor-not-allowed disabled:active:scale-100 px-3.5 text-[13px] leading-none font-medium text-ink-secondary shadow-[0_1px_2px_rgba(15,23,42,0.03)] transition-all duration-150 shrink-0';

// Crisp bordered mini-button for table row actions so actions never bleed into text
export const btnGhostCls =
  'inline-flex items-center justify-center gap-1 h-7 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-md border border-control-border bg-surface-subtle/80 hover:bg-surface-info hover:border-border-info hover:text-ink-info active:scale-[0.97] disabled:opacity-40 disabled:active:scale-100 px-2.5 text-xs leading-none font-medium text-ink-secondary transition-[color,background-color,border-color,transform] duration-150 shrink-0';

export const btnDangerCls =
  'inline-flex items-center justify-center gap-1 h-7 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-md border border-border-danger bg-surface-danger hover:bg-surface-danger-hover active:scale-[0.97] disabled:opacity-40 disabled:active:scale-100 px-2.5 text-xs leading-none font-medium text-ink-danger focus-visible:outline-focus-ring-danger transition-[color,background-color,border-color,transform] duration-150 shrink-0';

export const btnDangerToolbarCls =
  'inline-flex items-center justify-center gap-1.5 h-9 max-lg:h-auto max-lg:min-h-[44px] max-lg:min-w-[44px] rounded-lg border border-border-danger bg-surface-danger hover:bg-surface-danger-hover active:scale-[0.98] disabled:opacity-40 disabled:active:scale-100 px-3.5 text-[13px] leading-none font-medium text-ink-danger shadow-[0_1px_2px_rgba(15,23,42,0.03)] focus-visible:outline-focus-ring-danger transition-all duration-150 shrink-0';

export const tableThCls =
  'px-4 py-3 text-left text-[11.5px] font-semibold tracking-wide text-ink-muted bg-surface-subtle/85 border-b border-border-default whitespace-nowrap';

export const tableTdCls =
  'px-4 py-3.5 text-[13.5px] leading-snug text-ink-secondary border-b border-border-subtle align-middle tabular-nums';

export const stickyActionThCls =
  'px-4 py-3 text-right text-[11.5px] font-semibold tracking-wide text-ink-muted bg-surface-subtle border-b border-border-default whitespace-nowrap md:sticky md:right-0 md:z-10 md:shadow-[-8px_0_12px_-10px_rgba(15,23,42,0.12)] dark:md:shadow-[-8px_0_12px_-10px_rgba(8,10,14,0.45)]';

export const stickyActionTdCls =
  'px-4 py-3.5 text-right border-b border-border-subtle align-middle whitespace-nowrap md:sticky md:right-0 bg-surface-card group-hover/row:bg-surface-subtle md:shadow-[-8px_0_12px_-10px_rgba(15,23,42,0.1)] dark:md:shadow-[-8px_0_12px_-10px_rgba(8,10,14,0.45)] transition-colors duration-150';

// Scroll padding classes to prevent sticky headers and action columns from obscuring focused controls (WCAG 2.2 SC 2.4.11)
export const stickyHeaderScrollCls = 'scroll-pt-16';

export const stickyActionScrollCls = 'overflow-x-auto md:scroll-pr-96';
