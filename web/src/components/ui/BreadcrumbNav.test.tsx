import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { BreadcrumbNav } from '../ui/BreadcrumbNav';

describe('BreadcrumbNav', () => {
  it('renders a labeled nav landmark, ordered list, hidden separators, and clickable aria-current location', async () => {
    const user = userEvent.setup();
    const onRoot = vi.fn();
    const onMovies = vi.fn();
    const onRemux = vi.fn();

    const { container } = render(
      <BreadcrumbNav
        items={[
          { key: 'root', label: 'Media Drive', onClick: onRoot },
          { key: 'movies', label: 'Movies', onClick: onMovies },
          { key: 'remux', label: '4K Remux', onClick: onRemux },
        ]}
      />
    );

    const nav = screen.getByRole('navigation', { name: '目录路径' });
    const list = within(nav).getByRole('list');
    expect(list.tagName).toBe('OL');

    const listItems = within(list).getAllByRole('listitem');
    expect(listItems).toHaveLength(3);

    expect(listItems[0].querySelector('svg')).toBeNull();
    const sep1 = listItems[1].querySelector('svg');
    const sep2 = listItems[2].querySelector('svg');
    expect(sep1).toHaveAttribute('aria-hidden', 'true');
    expect(sep2).toHaveAttribute('aria-hidden', 'true');

    const rootBtn = within(nav).getByRole('button', { name: 'Media Drive' });
    const moviesBtn = within(nav).getByRole('button', { name: 'Movies' });
    const currentBtn = within(nav).getByRole('button', { name: '4K Remux' });

    expect(rootBtn).not.toHaveAttribute('aria-current');
    expect(moviesBtn).not.toHaveAttribute('aria-current');
    expect(currentBtn).toHaveAttribute('aria-current', 'location');
    expect(currentBtn).toBeEnabled();

    await user.click(rootBtn);
    await user.click(moviesBtn);
    await user.click(currentBtn);
    expect(onRoot).toHaveBeenCalledTimes(1);
    expect(onMovies).toHaveBeenCalledTimes(1);
    expect(onRemux).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports custom aria-label, caller styling, title, and drag-and-drop handlers', async () => {
    const onDragOver = vi.fn();
    const onDragLeave = vi.fn();
    const onDrop = vi.fn();

    const { container } = render(
      <BreadcrumbNav
        aria-label="左窗格 目录路径"
        className="custom-nav"
        listClassName="custom-list"
        itemClassName="custom-item"
        separatorClassName="custom-sep"
        items={[
          {
            key: 'root',
            label: '本地 STRM',
            title: '/data/strm',
            className: 'custom-crumb',
            onClick: vi.fn(),
            onDragOver,
            onDragLeave,
            onDrop,
          },
          {
            key: 'movies',
            label: 'Movies',
            title: '/data/strm/Movies',
            onClick: vi.fn(),
          },
        ]}
      />
    );

    const nav = screen.getByRole('navigation', { name: '左窗格 目录路径' });
    expect(nav).toHaveClass('custom-nav');
    const list = within(nav).getByRole('list');
    expect(list).toHaveClass('custom-list');

    const rootBtn = within(nav).getByRole('button', { name: '本地 STRM' });
    expect(rootBtn).toHaveAttribute('title', '/data/strm');
    expect(rootBtn).toHaveClass('custom-crumb');

    fireEvent.dragOver(rootBtn);
    fireEvent.dragLeave(rootBtn);
    fireEvent.drop(rootBtn);
    expect(onDragOver).toHaveBeenCalledTimes(1);
    expect(onDragLeave).toHaveBeenCalledTimes(1);
    expect(onDrop).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles single-item and empty lists cleanly', () => {
    const { rerender } = render(
      <BreadcrumbNav items={[{ key: 'only', label: '根目录', onClick: vi.fn() }]} />
    );

    const nav = screen.getByRole('navigation', { name: '目录路径' });
    const listItems = within(nav).getAllByRole('listitem');
    expect(listItems).toHaveLength(1);
    expect(listItems[0].querySelector('svg')).toBeNull();
    expect(within(nav).getByRole('button', { name: '根目录' })).toHaveAttribute(
      'aria-current',
      'location'
    );

    rerender(<BreadcrumbNav items={[]} />);
    expect(within(nav).queryAllByRole('listitem')).toHaveLength(0);
  });
});
