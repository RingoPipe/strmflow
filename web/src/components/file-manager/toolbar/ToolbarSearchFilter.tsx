import { Loader2 } from 'lucide-react';
import { FilterSelect, SearchField } from '../../ui/FormControls';
import { LiveStatus } from '../../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnGhostCls } from '../../ui/styles';
import {
  useFilePaneMeta,
  useFilePaneNavigation,
  useFilePaneSearch,
} from '../context/filePaneContext';
import { KIND_FILTER_OPTIONS, getSearchFieldConfig } from './toolbarHelpers';

export function ToolbarSearchFilter() {
  const { isGdrive } = useFilePaneMeta();
  const { listing, loading } = useFilePaneNavigation();
  const {
    searchMode,
    setSearchMode,
    searchInput,
    setSearchInput,
    searchingGlobal,
    kindFilter,
    setKindFilter,
    entryCounts,
    globalResults,
    setGlobalResults,
    cancelGlobalSearch,
    handleGlobalSearch,
  } = useFilePaneSearch();
  const clearGlobalSearch = () => {
    if (cancelGlobalSearch) {
      cancelGlobalSearch();
    } else {
      setGlobalResults(null);
    }
  };
  const filteredCount = listing ? entryCounts?.total : undefined;
  const hasGlobalResults = Boolean(globalResults);
  const { label, placeholder } = getSearchFieldConfig(searchMode, isGdrive);
  const statusMessage =
    loading || filteredCount === undefined
      ? ''
      : filteredCount === 0
        ? '当前目录暂无匹配项'
        : `当前筛选显示 ${filteredCount} 项`;

  return (
    <form
      onSubmit={(e) => void handleGlobalSearch(e)}
      className="relative flex flex-wrap items-center gap-1.5 flex-1 min-w-0"
    >
      {!hasGlobalResults && (
        <LiveStatus
          visuallyHidden
          ready={!loading && filteredCount !== undefined}
          debounceMs={250}
          message={statusMessage}
        />
      )}
      <ToggleButtonGroup
        ariaLabel="搜索模式"
        className="inline-flex rounded-lg border border-border-default bg-surface-subtle p-0.5 shrink-0"
      >
        <ToggleButton
          pressed={searchMode === 'local'}
          onClick={() => {
            setSearchMode('local');
            clearGlobalSearch();
          }}
          className={`px-2.5 lg:px-2 h-10 lg:h-6 rounded-[5px] text-xs lg:text-[11px] font-medium transition-[color,background-color,box-shadow] duration-150 ${
            searchMode === 'local'
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-muted hover:text-ink-primary'
          }`}
        >
          当前筛选
        </ToggleButton>
        <ToggleButton
          pressed={searchMode === 'global'}
          onClick={() => setSearchMode('global')}
          className={`px-2.5 lg:px-2 h-10 lg:h-6 rounded-[5px] text-xs lg:text-[11px] font-medium transition-[color,background-color,box-shadow] duration-150 ${
            searchMode === 'global'
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-muted hover:text-ink-primary'
          }`}
        >
          全局搜索
        </ToggleButton>
      </ToggleButtonGroup>

      <SearchField
        value={searchInput}
        onChange={(next) => {
          setSearchInput(next);
          if (!next.trim()) clearGlobalSearch();
        }}
        onClear={() => {
          setSearchInput('');
          clearGlobalSearch();
        }}
        label={label}
        placeholder={placeholder}
        size="compact"
        className="w-full sm:flex-1 sm:min-w-[140px]"
      />

      {searchMode === 'global' && (
        <button
          type="submit"
          disabled={searchingGlobal || !searchInput.trim()}
          aria-label={searchingGlobal ? '正在全局搜索' : undefined}
          aria-busy={searchingGlobal || undefined}
          className={`${btnGhostCls} lg:h-7`}
        >
          {searchingGlobal ? (
            <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" />
          ) : (
            '搜索'
          )}
        </button>
      )}

      <FilterSelect
        label="按文件类型筛选"
        size="compact"
        value={kindFilter}
        onChange={(e) => setKindFilter(e.target.value)}
        className="w-full sm:w-auto text-ink-secondary"
      >
        {KIND_FILTER_OPTIONS.map((opt) => (
          <option key={opt.value} value={opt.value}>
            {opt.label}
          </option>
        ))}
      </FilterSelect>
    </form>
  );
}
