import type { FmListResp, FmStorageMedium } from '../../../types';
import { resolveGdriveAccountSummary } from './toolbarHelpers';

export interface ToolbarGdriveAccountBarProps {
  activeMedium: FmStorageMedium;
  listing: FmListResp | null;
  readOnly: boolean;
}

export function ToolbarGdriveAccountBar({
  activeMedium,
  listing,
  readOnly,
}: ToolbarGdriveAccountBarProps) {
  const { accountEmail, accountName, readStreamSummary, writeStreamSummary } =
    resolveGdriveAccountSummary(activeMedium, listing, readOnly);

  return (
    <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-3.5 py-1.5 border-b border-slate-100 dark:border-zinc-800/80 bg-indigo-50/40 dark:bg-indigo-950/20 text-[11px]">
      <span
        title={accountEmail}
        className="inline-flex items-center gap-1 text-slate-700 dark:text-zinc-200 font-medium"
      >
        <span
          className={`h-1.5 w-1.5 rounded-full ${readOnly ? 'bg-amber-500' : 'bg-emerald-500'}`}
        />
        主账号：{accountName}
      </span>
      <span className="text-ink-subtle">|</span>
      <span className="inline-flex items-center gap-1 rounded bg-indigo-100/80 dark:bg-indigo-950/70 border border-indigo-200/80 dark:border-indigo-800/60 px-1.5 py-0.5 text-indigo-700 dark:text-indigo-300">
        {readStreamSummary}
      </span>
      <span
        className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
          readOnly
            ? 'bg-amber-50 dark:bg-amber-950/40 border-amber-200/80 dark:border-amber-800/60 text-amber-700 dark:text-amber-300'
            : 'bg-emerald-50 dark:bg-emerald-950/40 border-emerald-200/80 dark:border-emerald-800/60 text-emerald-700 dark:text-emerald-300'
        }`}
      >
        {writeStreamSummary}
      </span>
    </div>
  );
}
