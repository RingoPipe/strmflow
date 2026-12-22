import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { AccountListPagination } from './AccountListPagination';

describe('AccountListPagination', () => {
  it('renders nothing when filteredCount is 0', () => {
    const { container } = render(
      <AccountListPagination
        totalAccountsCount={10}
        filteredCount={0}
        safePage={1}
        totalPages={1}
        pageSize={15}
        visiblePageNumbers={[1]}
        onPageChange={vi.fn()}
        onPageSizeChange={vi.fn()}
      />
    );
    expect(container.firstChild).toBeNull();
  });

  it('displays range summary, filtered suffix, and handles page size and page clicks', async () => {
    const user = userEvent.setup();
    const onPageChange = vi.fn();
    const onPageSizeChange = vi.fn();

    render(
      <AccountListPagination
        totalAccountsCount={100}
        filteredCount={42}
        safePage={2}
        totalPages={3}
        pageSize={15}
        visiblePageNumbers={[1, 2, 3]}
        onPageChange={onPageChange}
        onPageSizeChange={onPageSizeChange}
      />
    );

    expect(screen.getByText(/显示第/)).toHaveTextContent(
      '显示第 16–30 条，共 42 条（全部 100 条）'
    );

    await user.selectOptions(screen.getByLabelText('每页条数'), '50');
    expect(onPageSizeChange).toHaveBeenCalledWith(50);

    await user.click(screen.getByRole('button', { name: '3' }));
    expect(onPageChange).toHaveBeenCalledWith(3);

    await user.click(screen.getByRole('button', { name: '上一页' }));
    const prevUpdater = onPageChange.mock.calls[1][0] as (prev: number) => number;
    expect(prevUpdater(2)).toBe(1);
    expect(prevUpdater(1)).toBe(1);

    await user.click(screen.getByRole('button', { name: '下一页' }));
    const nextUpdater = onPageChange.mock.calls[2][0] as (prev: number) => number;
    expect(nextUpdater(2)).toBe(3);
    expect(nextUpdater(3)).toBe(3);
  });

  it('disables prev on first page, disables next on last page, and renders ellipses', () => {
    const { rerender } = render(
      <AccountListPagination
        totalAccountsCount={150}
        filteredCount={150}
        safePage={1}
        totalPages={10}
        pageSize={15}
        visiblePageNumbers={[1, 2, 'ellipsis', 10]}
        onPageChange={vi.fn()}
        onPageSizeChange={vi.fn()}
      />
    );

    expect(screen.queryByText(/全部 150 条/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '上一页' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '下一页' })).toBeEnabled();
    expect(screen.getByText('…')).toBeInTheDocument();

    rerender(
      <AccountListPagination
        totalAccountsCount={150}
        filteredCount={150}
        safePage={10}
        totalPages={10}
        pageSize={15}
        visiblePageNumbers={[1, 'ellipsis', 9, 10]}
        onPageChange={vi.fn()}
        onPageSizeChange={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: '上一页' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '下一页' })).toBeDisabled();
    expect(screen.getByText(/显示第/)).toHaveTextContent('显示第 136–150 条，共 150 条');
  });

  it('renders page controls inside a labelled PaginationNav landmark with aria-current and passes axe audit', async () => {
    const { container } = render(
      <AccountListPagination
        totalAccountsCount={150}
        filteredCount={150}
        safePage={2}
        totalPages={10}
        pageSize={15}
        visiblePageNumbers={[1, 2, 3, 'ellipsis', 10]}
        onPageChange={vi.fn()}
        onPageSizeChange={vi.fn()}
      />
    );

    const nav = screen.getByRole('navigation', { name: '账号列表分页' });
    expect(nav).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '1' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('button', { name: '2' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('button', { name: '3' })).not.toHaveAttribute('aria-current');
    expect(screen.getByText('…')).toHaveAttribute('aria-hidden', 'true');

    const chevrons = nav.querySelectorAll('svg');
    expect(chevrons.length).toBe(2);
    for (const svg of chevrons) {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    }

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
