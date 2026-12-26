import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { CloudStatusRule } from '../../types/config';
import { MountChecksTab } from './MountChecksTab';

function makeCheck(overrides: Partial<CloudStatusRule> = {}): CloudStatusRule {
  return {
    id: 'mnt-1',
    name: 'GD Mount',
    enabled: true,
    sign_file: '/mnt/rclone/gd/.mount_ok',
    sign_file_url: 'http://127.0.0.1:5244/api/public/settings',
    ...overrides,
  };
}

describe('MountChecksTab', () => {
  it('renders empty state when no mount check groups exist', async () => {
    const { container } = render(
      <MountChecksTab
        checks={[]}
        onToggle={vi.fn(async () => {})}
        onTest={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂无掉盘检测配置组')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mount check rows with dash fallbacks and triggers toggle, probe test, edit, and delete', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn(async () => {});
    const onTest = vi.fn(async () => {});
    const onEdit = vi.fn();
    const onDelete = vi.fn(async () => {});
    const checks = [
      makeCheck(),
      makeCheck({
        id: 'mnt-2',
        name: 'Remote Only',
        enabled: false,
        sign_file: '',
        sign_file_url: '',
      }),
    ];

    const { container } = render(
      <MountChecksTab
        checks={checks}
        onToggle={onToggle}
        onTest={onTest}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.getByText('GD Mount')).toBeInTheDocument();
    expect(screen.getByText('/mnt/rclone/gd/.mount_ok')).toBeInTheDocument();
    expect(screen.getAllByText('-')).toHaveLength(2);

    await user.click(screen.getByRole('switch', { name: '启用掉盘检测 GD Mount' }));
    expect(onToggle).toHaveBeenCalledWith(0, false);

    const probeButtons = screen.getAllByRole('button', { name: '探活测试' });
    await user.click(probeButtons[0]);
    expect(onTest).toHaveBeenCalledWith(checks[0]);

    const editButtons = screen.getAllByRole('button', { name: '编辑' });
    await user.click(editButtons[1]);
    expect(onEdit).toHaveBeenCalledWith(1, checks[1]);

    await user.click(screen.getByRole('button', { name: '删除掉盘检测 Remote Only' }));
    expect(onDelete).toHaveBeenCalledWith(1);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mobile card layout for empty and populated mount checks', async () => {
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
      const checks = [
        makeCheck(),
        makeCheck({
          id: 'mnt-2',
          name: 'Empty Paths',
          enabled: false,
          sign_file: '',
          sign_file_url: '',
        }),
      ];

      const { container, rerender } = render(
        <MountChecksTab
          checks={[]}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText('暂无掉盘检测配置组')).toBeInTheDocument();

      rerender(
        <MountChecksTab
          checks={checks}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText('本地：/mnt/rclone/gd/.mount_ok')).toBeInTheDocument();
      expect(
        screen.getByText('远程：http://127.0.0.1:5244/api/public/settings')
      ).toBeInTheDocument();

      await user.click(screen.getByRole('switch', { name: '启用掉盘检测 GD Mount' }));
      expect(onToggle).toHaveBeenCalledWith(0, false);
      await user.click(screen.getAllByRole('button', { name: '探活测试' })[0]);
      expect(onTest).toHaveBeenCalledWith(checks[0]);
      await user.click(screen.getAllByRole('button', { name: '编辑' })[1]);
      expect(onEdit).toHaveBeenCalledWith(1, checks[1]);
      await user.click(screen.getByRole('button', { name: '删除掉盘检测 Empty Paths' }));
      expect(onDelete).toHaveBeenCalledWith(1);

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });
});
