import React from 'react';
import { Loader2 } from 'lucide-react';
import { FilterSelect, SearchField, btnGhostCls } from '../../UiPrimitives';
import { KIND_FILTER_OPTIONS, getSearchFieldConfig } from './toolbarHelpers';

interface ToolbarSearchFilterProps {
  isGdrive: boolean;
  searchMode: 'local' | 'global';
  searchInput: string;
  searchingGlobal: boolean;
  kindFilter: string;
  onSelectLocalMode: () => void;
  onSelectGlobalMode: () => void;
  onSearchInputChange: (next: string) => void;
  onSearchClear: () => void;
  onSubmitGlobalSearch: (e: React.FormEvent) => void;
  onKindFilterChange: (kind: string) => void;
}

export function ToolbarSearchFilter({
  isGdrive,
  searchMode,
  searchInput,
  searchingGlobal,
  kindFilter,
  onSelectLocalMode,
  onSelectGlobalMode,
  onSearchInputChange,
  onSearchClear,
  onSubmitGlobalSearch,
  onKindFilterChange,
}: ToolbarSearchFilterProps) {
  const { label, placeholder } = getSearchFieldConfig(searchMode, isGdrive);

  return (
    <form
      onSubmit={onSubmitGlobalSearch}
      className="flex flex-wrap items-center gap-1.5 flex-1 min-w-0"
    >
      <div className="inline-flex rounded-lg border border-border-default bg-surface-subtle p-0.5 shrink-0">
        <button
          type="button"
          onClick={onSelectLocalMode}
          className={`px-2.5 lg:px-2 h-10 lg:h-6 rounded-[5px] text-xs lg:text-[11px] font-medium transition-[color,background-color,box-shadow] duration-150 ${
            searchMode === 'local'
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-muted hover:text-ink-primary'
          }`}
        >
          当前筛选
        </button>
        <button
          type="button"
          onClick={onSelectGlobalMode}
          className={`px-2.5 lg:px-2 h-10 lg:h-6 rounded-[5px] text-xs lg:text-[11px] font-medium transition-[color,background-color,box-shadow] duration-150 ${
            searchMode === 'global'
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-muted hover:text-ink-primary'
          }`}
        >
          全局搜索
        </button>
      </div>

      <SearchField
        value={searchInput}
        onChange={onSearchInputChange}
        onClear={onSearchClear}
        label={label}
        placeholder={placeholder}
        className="w-full sm:flex-1 sm:min-w-[140px]"
        inputClassName="w-full h-11 lg:h-7 rounded-md border border-border-default hover:border-border-strong bg-surface-card pl-7 pr-9 lg:pr-8 text-base lg:text-xs text-ink-primary placeholder:text-ink-subtle focus:border-ink-success"
      />

      {searchMode === 'global' && (
        <button
          type="submit"
          disabled={searchingGlobal || !searchInput.trim()}
          className={`${btnGhostCls} lg:h-7`}
        >
          {searchingGlobal ? <Loader2 className="h-3 w-3 animate-spin" /> : '搜索'}
        </button>
      )}

      <FilterSelect
        label="按文件类型筛选"
        value={kindFilter}
        onChange={(e) => onKindFilterChange(e.target.value)}
        className="w-full sm:w-auto h-11 lg:h-7 rounded-md border border-border-default hover:border-border-strong bg-surface-card px-2 text-base lg:text-xs text-ink-secondary"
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
