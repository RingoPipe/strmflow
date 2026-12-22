import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { PaginationNav } from './PaginationNav';

describe('PaginationNav', () => {
  it('renders a labelled nav landmark with aria-current on the active page and hides decorative markers', async () => {
    const user = userEvent.setup();
    const onPageChange = vi.fn();

    const { container } = render(
      <PaginationNav
        ariaLabel="账号列表分页"
        currentPage={2}
        totalPages={10}
        visiblePages={[1, 2, 3, 'ellipsis', 10]}
        onPageChange={onPageChange}
      />
    );

    const nav = screen.getByRole('navigation', { name: '账号列表分页' });
    expect(nav).toBeInTheDocument();

    expect(screen.getByRole('button', { name: '1' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('button', { name: '2' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('button', { name: '3' })).not.toHaveAttribute('aria-current');
    expect(screen.getByRole('button', { name: '10' })).not.toHaveAttribute('aria-current');

    const ellipsis = screen.getByText('…');
    expect(ellipsis).toHaveAttribute('aria-hidden', 'true');

    const svgs = nav.querySelectorAll('svg');
    expect(svgs.length).toBe(2);
    for (const svg of svgs) {
      expect(svg).toHaveAttribute('aria-hidden', 'true');
    }

    await user.click(screen.getByRole('button', { name: '10' }));
    expect(onPageChange).toHaveBeenCalledWith(10);

    await user.click(screen.getByRole('button', { name: '上一页' }));
    const prevUpdater = onPageChange.mock.calls[1][0] as (prev: number) => number;
    expect(prevUpdater(2)).toBe(1);
    expect(prevUpdater(1)).toBe(1);

    await user.click(screen.getByRole('button', { name: '下一页' }));
    const nextUpdater = onPageChange.mock.calls[2][0] as (prev: number) => number;
    expect(nextUpdater(2)).toBe(3);
    expect(nextUpdater(10)).toBe(10);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('disables previous button on first page and next button on last page', () => {
    const { rerender } = render(
      <PaginationNav
        ariaLabel="任务分页"
        currentPage={1}
        totalPages={3}
        visiblePages={[1, 2, 3]}
        onPageChange={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: '上一页' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '下一页' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '1' })).toHaveAttribute('aria-current', 'page');

    rerender(
      <PaginationNav
        ariaLabel="任务分页"
        currentPage={3}
        totalPages={3}
        visiblePages={[1, 2, 3]}
        onPageChange={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: '上一页' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '下一页' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '3' })).toHaveAttribute('aria-current', 'page');
  });
});
