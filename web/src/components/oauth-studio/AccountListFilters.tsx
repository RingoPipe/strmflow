import { useRef } from 'react';
import { Search, X } from 'lucide-react';
import type { AccountPool } from '../../types/accounts';
import { FilterSelect } from '../ui/FormControls';
import { LiveStatus } from '../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { inputCls } from '../ui/styles';
import type { AccountTypeFilter } from './types';

interface AccountListFiltersProps {
  totalAccountsCount: number;
  filteredCount?: number;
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
  filteredCount,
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
  const searchInputRef = useRef<HTMLInputElement>(null);
  const statusMessage =
    filteredCount === undefined
      ? ''
      : filteredCount === 0
        ? totalAccountsCount === 0
          ? '暂无授权账号'
          : '没有符合当前筛选条件的账号'
        : `当前显示 ${filteredCount} 个授权账号`;

  return (
    <div className="relative flex flex-col sm:flex-row sm:flex-wrap sm:items-center justify-between gap-2.5">
      <LiveStatus visuallyHidden debounceMs={250} message={statusMessage} />
      <div className="flex flex-col sm:flex-row sm:flex-wrap sm:items-center gap-2 w-full sm:w-auto">
        <ToggleButtonGroup
          ariaLabel="按账号类型筛选"
          className="inline-flex w-full sm:w-auto items-center rounded-lg border border-border-default bg-surface-subtle p-0.5 text-xs"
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
                className={`flex-1 sm:flex-initial inline-flex items-center justify-center gap-1 rounded-[6px] px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 font-medium transition-[color,background-color,box-shadow] duration-150 ${
                  active
                    ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <span>{item.label}</span>
                <span className="font-mono tabular-nums text-[11px] text-ink-muted">
                  {item.count}
                </span>
              </ToggleButton>
            );
          })}
        </ToggleButtonGroup>

        {pools.length > 0 && (
          <FilterSelect
            label="按号池筛选"
            size="compact"
            value={poolFilter}
            onChange={(e) => onPoolFilterChange(e.target.value)}
            className="w-full sm:w-auto sm:max-w-[220px] lg:h-8 rounded-lg px-2.5 text-ink-secondary"
          >
            <option value="all">全部号池归属</option>
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                号池：{p.name} ({p.account_ids.length})
              </option>
            ))}
            <option value="__unpooled__">未入池账号</option>
          </FilterSelect>
        )}
      </div>

      <div className="relative w-full sm:flex-1 sm:min-w-[190px] sm:max-w-xs">
        <Search
          className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted"
          aria-hidden="true"
        />
        <input
          ref={searchInputRef}
          type="text"
          aria-label="搜索备注、邮箱或 GCP 项目"
          value={search}
          onChange={(e) => onSearchChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && search) {
              e.preventDefault();
              onSearchChange('');
            }
          }}
          placeholder="搜索备注 / 邮箱 / GCP 项目..."
          className={`${inputCls} lg:h-8 pl-8 ${search ? 'pr-11 lg:pr-8' : 'pr-3'} py-1 lg:text-xs`}
        />
        {search && (
          <button
            type="button"
            aria-label="清空搜索"
            onClick={() => {
              onSearchChange('');
              searchInputRef.current?.focus();
            }}
            title="清空搜索"
            className="absolute right-0 lg:right-1 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 text-ink-muted hover:text-ink-primary"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
}
