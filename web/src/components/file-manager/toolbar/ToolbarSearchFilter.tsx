import React from 'react';
import { Loader2 } from 'lucide-react';
import { FilterSelect, SearchField, btnGhostCls } from '../../UiPrimitives';
import { KIND_FILTER_OPTIONS, getSearchFieldConfig } from './toolbarHelpers';

export interface ToolbarSearchFilterProps {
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
      <div className="inline-flex rounded-md border border-slate-200 dark:border-zinc-700 overflow-hidden shrink-0">
        <button
          type="button"
          onClick={onSelectLocalMode}
          className={`px-2.5 lg:px-2 h-11 lg:h-7 text-xs lg:text-[11px] font-medium transition-colors ${
            searchMode === 'local'
              ? 'bg-blue-600 text-white'
              : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
          }`}
        >
          当前筛选
        </button>
        <button
          type="button"
          onClick={onSelectGlobalMode}
          className={`px-2.5 lg:px-2 h-11 lg:h-7 text-xs lg:text-[11px] font-medium transition-colors ${
            searchMode === 'global'
              ? 'bg-blue-600 text-white'
              : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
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
        className="flex-1 min-w-[140px]"
        inputClassName="w-full h-11 lg:h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 pl-7 pr-9 lg:pr-8 text-xs text-slate-800 dark:text-zinc-100 placeholder:text-ink-subtle focus:border-blue-500 focus:outline-none"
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
        className="h-11 lg:h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-300"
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
