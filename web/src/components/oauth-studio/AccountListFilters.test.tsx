import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makePool } from '../../test/fixtures';
import { AccountListFilters } from './AccountListFilters';

describe('AccountListFilters', () => {
  it('renders type tabs with counts and invokes onTypeFilterChange', async () => {
    const user = userEvent.setup();
    const onTypeFilterChange = vi.fn();

    render(
      <AccountListFilters
        totalAccountsCount={12}
        oauthAccountsCount={3}
        saAccountsCount={9}
        pools={[]}
        typeFilter="oauth"
        poolFilter="all"
        search=""
        onTypeFilterChange={onTypeFilterChange}
        onPoolFilterChange={vi.fn()}
        onSearchChange={vi.fn()}
      />
    );

    const allBtn = screen.getByRole('button', { name: /全部\s*12/ });
    const oauthBtn = screen.getByRole('button', { name: /OAuth\s*3/ });
    const saBtn = screen.getByRole('button', { name: /SA\s*9/ });

    expect(oauthBtn).toHaveAttribute('aria-pressed', 'true');
    expect(allBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByLabelText('按号池筛选')).not.toBeInTheDocument();

    await user.click(allBtn);
    await user.click(saBtn);
    expect(onTypeFilterChange).toHaveBeenNthCalledWith(1, 'all');
    expect(onTypeFilterChange).toHaveBeenNthCalledWith(2, 'sa');
  });

  it('renders pool selector when pools are present and invokes onPoolFilterChange', async () => {
    const user = userEvent.setup();
    const onPoolFilterChange = vi.fn();
    const pools = [
      makePool({ id: 'pool-a', name: 'Main Pool', account_ids: ['sa-1', 'sa-2'] }),
      makePool({ id: 'pool-b', name: 'Empty Pool', account_ids: [] }),
    ];

    render(
      <AccountListFilters
        totalAccountsCount={2}
        oauthAccountsCount={0}
        saAccountsCount={2}
        pools={pools}
        typeFilter="all"
        poolFilter="all"
        search=""
        onTypeFilterChange={vi.fn()}
        onPoolFilterChange={onPoolFilterChange}
        onSearchChange={vi.fn()}
      />
    );

    const select = screen.getByLabelText('按号池筛选');
    expect(screen.getByRole('option', { name: '全部号池归属' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: '号池：Main Pool (2)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: '号池：Empty Pool (0)' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: '未入池账号' })).toBeInTheDocument();

    await user.selectOptions(select, 'pool-a');
    expect(onPoolFilterChange).toHaveBeenCalledWith('pool-a');

    await user.selectOptions(select, '__unpooled__');
    expect(onPoolFilterChange).toHaveBeenCalledWith('__unpooled__');
  });

  it('handles search input changes and conditional clear button', async () => {
    const user = userEvent.setup();
    const onSearchChange = vi.fn();

    const { rerender } = render(
      <AccountListFilters
        totalAccountsCount={5}
        oauthAccountsCount={2}
        saAccountsCount={3}
        pools={[]}
        typeFilter="all"
        poolFilter="all"
        search=""
        onTypeFilterChange={vi.fn()}
        onPoolFilterChange={vi.fn()}
        onSearchChange={onSearchChange}
      />
    );

    const input = screen.getByLabelText('搜索备注、邮箱或 GCP 项目');
    expect(screen.queryByRole('button', { name: '清空搜索' })).not.toBeInTheDocument();

    await user.type(input, 'a');
    expect(onSearchChange).toHaveBeenCalledWith('a');

    rerender(
      <AccountListFilters
        totalAccountsCount={5}
        oauthAccountsCount={2}
        saAccountsCount={3}
        pools={[]}
        typeFilter="all"
        poolFilter="all"
        search="alpha"
        onTypeFilterChange={vi.fn()}
        onPoolFilterChange={vi.fn()}
        onSearchChange={onSearchChange}
      />
    );

    const clearBtn = screen.getByRole('button', { name: '清空搜索' });
    expect(clearBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    const searchIcon = input.parentElement?.querySelector('svg');
    expect(searchIcon).toHaveAttribute('aria-hidden', 'true');
    await user.click(clearBtn);
    expect(onSearchChange).toHaveBeenLastCalledWith('');
    expect(document.activeElement).toBe(input);

    // Pressing Escape while focused clears non-empty search text.
    onSearchChange.mockClear();
    await user.keyboard('{Escape}');
    expect(onSearchChange).toHaveBeenCalledWith('');
  });

  it('announces debounced filtered account counts and empty state without moving focus', async () => {
    vi.useFakeTimers();
    try {
      const { container, rerender } = render(
        <AccountListFilters
          totalAccountsCount={5}
          filteredCount={5}
          oauthAccountsCount={2}
          saAccountsCount={3}
          pools={[]}
          typeFilter="all"
          poolFilter="all"
          search=""
          onTypeFilterChange={vi.fn()}
          onPoolFilterChange={vi.fn()}
          onSearchChange={vi.fn()}
        />
      );

      const liveRegion = screen.getByRole('status');
      expect(liveRegion).toHaveAttribute('aria-live', 'polite');
      expect(liveRegion).toHaveAttribute('aria-atomic', 'true');
      expect(liveRegion).toHaveTextContent('');

      const input = screen.getByLabelText('搜索备注、邮箱或 GCP 项目');
      input.focus();

      rerender(
        <AccountListFilters
          totalAccountsCount={5}
          filteredCount={2}
          oauthAccountsCount={2}
          saAccountsCount={3}
          pools={[]}
          typeFilter="oauth"
          poolFilter="all"
          search="owner"
          onTypeFilterChange={vi.fn()}
          onPoolFilterChange={vi.fn()}
          onSearchChange={vi.fn()}
        />
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('当前显示 2 个授权账号');
      expect(document.activeElement).toBe(input);

      rerender(
        <AccountListFilters
          totalAccountsCount={5}
          filteredCount={0}
          oauthAccountsCount={2}
          saAccountsCount={3}
          pools={[]}
          typeFilter="oauth"
          poolFilter="all"
          search="none"
          onTypeFilterChange={vi.fn()}
          onPoolFilterChange={vi.fn()}
          onSearchChange={vi.fn()}
        />
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('没有符合当前筛选条件的账号');
      expect(document.activeElement).toBe(input);

      rerender(
        <AccountListFilters
          totalAccountsCount={0}
          filteredCount={0}
          oauthAccountsCount={0}
          saAccountsCount={0}
          pools={[]}
          typeFilter="all"
          poolFilter="all"
          search=""
          onTypeFilterChange={vi.fn()}
          onPoolFilterChange={vi.fn()}
          onSearchChange={vi.fn()}
        />
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
      });
      expect(liveRegion).toHaveTextContent('暂无授权账号');

      vi.useRealTimers();
      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });
});
