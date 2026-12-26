import { useFilePaneNavigation, useFilePaneSearch } from '../context/filePaneContext';
import { formatGlobalSearchSummary } from './toolbarHelpers';

export function ToolbarStatusBanners() {
  const { error } = useFilePaneNavigation();
  const { globalResults, setGlobalResults, cancelGlobalSearch, setSearchInput, setSearchMode } =
    useFilePaneSearch();

  return (
    <>
      {globalResults && (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-b border-border-subtle bg-surface-subtle/60 text-xs text-ink-secondary"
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
            onClick={() => {
              if (cancelGlobalSearch) {
                cancelGlobalSearch();
              } else {
                setGlobalResults(null);
              }
              setSearchInput('');
              setSearchMode('local');
            }}
            className="underline hover:no-underline"
          >
            返回目录浏览
          </button>
        </div>
      )}

      {error && (
        <div
          role="alert"
          className="px-3.5 py-2.5 bg-surface-danger border-b border-border-danger text-xs text-ink-danger"
        >
          {error}
        </div>
      )}
    </>
  );
}
