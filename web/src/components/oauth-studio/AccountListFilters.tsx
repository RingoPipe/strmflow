import { Search, X } from 'lucide-react';
import type { AccountPool } from '../../types';
import { ToggleButton, ToggleButtonGroup, inputCls } from '../UiPrimitives';
import type { AccountTypeFilter } from './types';

interface AccountListFiltersProps {
  totalAccountsCount: number;
  oauthAccountsCount: number;
  saAccountsCount: number;
  pools: AccountPool[];
  typeFilter: AccountTypeFilter;
  poolFilter: string;
  search: string;
  onTypeFilterChange: (next: AccountTypeFilter) => void;
  onPoolFilterChange: (next: string) => void;
  onSearchChange: (next: string) => void;
}

export function AccountListFilters({
  totalAccountsCount,
  oauthAccountsCount,
  saAccountsCount,
  pools,
  typeFilter,
  poolFilter,
  search,
  onTypeFilterChange,
  onPoolFilterChange,
  onSearchChange,
}: AccountListFiltersProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2.5 border-b border-slate-100 dark:border-zinc-800 px-4 py-2.5 bg-slate-50/50 dark:bg-zinc-900/40">
      <div className="flex flex-wrap items-center gap-2">
        <ToggleButtonGroup
          ariaLabel="按账号类型筛选"
          className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs"
        >
          {(
            [
              { key: 'all', label: '全部', count: totalAccountsCount },
              { key: 'oauth', label: 'OAuth', count: oauthAccountsCount },
              { key: 'sa', label: 'SA', count: saAccountsCount },
            ] as const
          ).map((item) => {
            const active = typeFilter === item.key;
            return (
              <ToggleButton
                key={item.key}
                pressed={active}
                onClick={() => onTypeFilterChange(item.key)}
                className={`inline-flex items-center justify-center gap-1 rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-colors ${
                  active
                    ? 'bg-blue-600 text-white shadow-xs'
                    : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                }`}
              >
                <span>{item.label}</span>
                <span
                  className={`tabular-nums text-[11px] ${
                    active ? 'text-blue-100' : 'text-ink-muted'
                  }`}
                >
                  {item.count}
                </span>
              </ToggleButton>
            );
          })}
        </ToggleButtonGroup>

        {pools.length > 0 && (
          <select
            value={poolFilter}
            onChange={(e) => onPoolFilterChange(e.target.value)}
            className="h-11 lg:h-8 max-w-[220px] shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
            aria-label="按号池筛选"
          >
            <option value="all">全部号池归属</option>
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                号池：{p.name} ({p.account_ids.length})
              </option>
            ))}
            <option value="__unpooled__">未入池账号</option>
          </select>
        )}
      </div>

      <div className="relative flex-1 min-w-[190px] max-w-xs">
        <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
        <input
          type="text"
          aria-label="搜索备注、邮箱或 GCP 项目"
          value={search}
          onChange={(e) => onSearchChange(e.target.value)}
          placeholder="搜索备注 / 邮箱 / GCP 项目..."
          className={`${inputCls} lg:h-8 pl-8 ${search ? 'pr-11 lg:pr-7' : 'pr-3'} py-1 text-xs`}
        />
        {search && (
          <button
            type="button"
            aria-label="清空搜索"
            onClick={() => onSearchChange('')}
            title="清空搜索"
            className="absolute right-0 lg:right-2 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 text-ink-muted hover:text-ink-primary"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
    </div>
  );
}
