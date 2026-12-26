import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { RcloneTarget } from '../../types/config';
import { RcloneTargetsTab } from './RcloneTargetsTab';

function makeRclone(overrides: Partial<RcloneTarget> = {}): RcloneTarget {
  return {
    id: 'rc-1',
    name: 'Main Rclone',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: '/vfs/refresh',
    username: 'admin',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [{ from_prefix: '/gd', to_prefix: '/mnt/gd' }],
    regex_mappings: [{ regex: '^/a/(.*)$', replacement: '/b/$1' }],
    ...overrides,
  };
}

describe('RcloneTargetsTab', () => {
  it('renders empty state when no targets exist', async () => {
    const { container } = render(
      <RcloneTargetsTab
        targets={[]}
        onToggle={vi.fn(async () => {})}
        onTest={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂无 Rclone RC 实例')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders targets with rule counts and triggers toggle, test, edit, and delete callbacks', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn(async () => {});
    const onTest = vi.fn(async () => {});
    const onEdit = vi.fn();
    const onDelete = vi.fn(async () => {});
    const targets = [
      makeRclone(),
      makeRclone({
        id: 'rc-2',
        name: 'Async Rclone',
        enabled: false,
        wait_sync: false,
        mappings: [],
        regex_mappings: [],
      }),
    ];

    const { container } = render(
      <RcloneTargetsTab
        targets={targets}
        onToggle={onToggle}
        onTest={onTest}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.getByText('Main Rclone')).toBeInTheDocument();
    expect(screen.getByText('Async Rclone')).toBeInTheDocument();
    expect(screen.getByText('是')).toBeInTheDocument();
    expect(screen.getByText('否')).toBeInTheDocument();
    // Main Rclone has 1 prefix + 1 regex = 2 rules; Async Rclone has 0
    expect(screen.getByText('2')).toBeInTheDocument();
    expect(screen.getByText('0')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '启用 Rclone Main Rclone' }));
    expect(onToggle).toHaveBeenCalledWith(0, false);

    const testButtons = screen.getAllByRole('button', { name: '测试' });
    await user.click(testButtons[1]);
    expect(onTest).toHaveBeenCalledWith(targets[1]);

    const editButtons = screen.getAllByRole('button', { name: '编辑' });
    await user.click(editButtons[0]);
    expect(onEdit).toHaveBeenCalledWith(0, targets[0]);

    await user.click(screen.getByRole('button', { name: '删除 Rclone Async Rclone' }));
    expect(onDelete).toHaveBeenCalledWith(1, targets[1]);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mobile card layout for empty and populated Rclone targets', async () => {
    const user = userEvent.setup();
    const origMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('max-width: 767px'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    try {
      const onToggle = vi.fn(async () => {});
      const onTest = vi.fn(async () => {});
      const onEdit = vi.fn();
      const onDelete = vi.fn(async () => {});
      const targets = [
        makeRclone(),
        makeRclone({
          id: 'rc-2',
          name: 'Async Rclone',
          enabled: false,
          wait_sync: false,
          mappings: [],
          regex_mappings: [],
        }),
      ];

      const { container, rerender } = render(
        <RcloneTargetsTab
          targets={[]}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText('暂无 Rclone RC 实例')).toBeInTheDocument();

      rerender(
        <RcloneTargetsTab
          targets={targets}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText(/等待同步 是 · 2 条规则/)).toBeInTheDocument();
      expect(screen.getByText(/等待同步 否 · 0 条规则/)).toBeInTheDocument();

      await user.click(screen.getByRole('switch', { name: '启用 Rclone Main Rclone' }));
      expect(onToggle).toHaveBeenCalledWith(0, false);
      await user.click(screen.getAllByRole('button', { name: '测试' })[1]);
      expect(onTest).toHaveBeenCalledWith(targets[1]);
      await user.click(screen.getAllByRole('button', { name: '编辑' })[0]);
      expect(onEdit).toHaveBeenCalledWith(0, targets[0]);
      await user.click(screen.getByRole('button', { name: '删除 Rclone Async Rclone' }));
      expect(onDelete).toHaveBeenCalledWith(1, targets[1]);

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });

  it('disables row test button and sets aria-busy when testingId matches a target', () => {
    const targets = [makeRclone({ id: 'rc-1', name: 'Main Rclone' })];
    render(
      <RcloneTargetsTab
        targets={targets}
        testingId="rc-1"
        onToggle={vi.fn(async () => {})}
        onTest={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    const busyBtn = screen.getByRole('button', { name: '测试中...' });
    expect(busyBtn).toBeDisabled();
    expect(busyBtn).toHaveAttribute('aria-busy', 'true');
  });
});
