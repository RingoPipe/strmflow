import { stickyHeaderScrollCls } from '../../ui/styles';

export const CLEANUP_TH_CLS =
  'sticky top-0 z-10 px-3 py-2 text-left text-[11px] font-semibold text-slate-600 dark:text-zinc-300 bg-surface-subtle border-b border-border-default whitespace-nowrap';

export const CLEANUP_TD_CLS = 'px-3 py-2 text-xs text-slate-800 dark:text-zinc-200 align-middle';

export const OK_PILL_CLS =
  'inline-flex items-center gap-1 whitespace-nowrap rounded-full bg-surface-success border border-border-success px-2 py-0.5 text-[11px] font-semibold text-ink-success';

export const WAIT_PILL_CLS =
  'inline-flex items-center whitespace-nowrap rounded-full bg-surface-warning border border-border-warning px-2 py-0.5 text-[11px] font-medium text-ink-warning';

export const ERR_PILL_CLS =
  'inline-flex items-center whitespace-nowrap rounded-full bg-surface-danger border border-border-danger px-2 py-0.5 text-[11px] font-medium text-ink-danger';

export const REPORT_TABLE_CONTAINER_CLS = `rounded-md border border-border-default bg-white dark:bg-surface-canvas max-h-56 overflow-y-auto ${stickyHeaderScrollCls}`;
