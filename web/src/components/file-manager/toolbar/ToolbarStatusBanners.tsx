import type { FmEntry } from '../../../types';
import { formatGlobalSearchSummary } from './toolbarHelpers';

interface ToolbarStatusBannersProps {
  globalResults: {
    query: string;
    truncated: boolean;
    entries: FmEntry[];
  } | null;
  error: string;
  onExitGlobalSearch: () => void;
}

export function ToolbarStatusBanners({
  globalResults,
  error,
  onExitGlobalSearch,
}: ToolbarStatusBannersProps) {
  return (
    <>
      {globalResults && (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-b border-indigo-100 dark:border-indigo-900/50 bg-indigo-50/50 dark:bg-indigo-950/20 text-xs text-indigo-700 dark:text-indigo-300"
        >
          <span>
            {formatGlobalSearchSummary(
              globalResults.query,
              globalResults.entries.length,
              globalResults.truncated
            )}
          </span>
          <button
            type="button"
            onClick={onExitGlobalSearch}
            className="underline hover:no-underline"
          >
            返回目录浏览
          </button>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="px-3.5 py-2.5 bg-red-50 dark:bg-red-950/40 border-b border-red-200 dark:border-red-900/60 text-xs text-red-600 dark:text-red-300"
        >
          {error}
        </div>
      )}
    </>
  );
}
