import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AlistTarget } from '../../types/config';
import { AlistTargetsTab } from './AlistTargetsTab';

function makeAlist(overrides: Partial<AlistTarget> = {}): AlistTarget {
  return {
    id: 'al-1',
    name: 'Main Alist',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: '',
    timeout_seconds: 60,
    mappings: [{ from_prefix: '/gd', to_prefix: '/alist/gd' }],
    regex_mappings: [],
    ...overrides,
  };
}

describe('AlistTargetsTab', () => {
  it('renders empty state when no Alist targets exist', async () => {
    const { container } = render(
      <AlistTargetsTab
        targets={[]}
        onToggle={vi.fn(async () => {})}
        onTest={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂无 Alist 实例')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders Alist targets and wires toggle, test, edit, and delete callbacks', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn(async () => {});
    const onTest = vi.fn(async () => {});
    const onEdit = vi.fn();
    const onDelete = vi.fn(async () => {});
    const target = makeAlist();

    const { container } = render(
      <AlistTargetsTab
        targets={[target]}
        onToggle={onToggle}
        onTest={onTest}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.getByText('Main Alist')).toBeInTheDocument();
    expect(screen.getByText('http://127.0.0.1:5244')).toBeInTheDocument();
    expect(screen.getByText('1')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '启用 Alist Main Alist' }));
    expect(onToggle).toHaveBeenCalledWith(0, false);

    await user.click(screen.getByRole('button', { name: '测试' }));
    expect(onTest).toHaveBeenCalledWith(target);

    await user.click(screen.getByRole('button', { name: '编辑' }));
    expect(onEdit).toHaveBeenCalledWith(0, target);

    await user.click(screen.getByRole('button', { name: '删除 Alist Main Alist' }));
    expect(onDelete).toHaveBeenCalledWith(0, target);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mobile card layout for empty and populated Alist targets', async () => {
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
      const target = makeAlist();

      const { container, rerender } = render(
        <AlistTargetsTab
          targets={[]}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText('暂无 Alist 实例')).toBeInTheDocument();

      rerender(
        <AlistTargetsTab
          targets={[target]}
          onToggle={onToggle}
          onTest={onTest}
          onEdit={onEdit}
          onDelete={onDelete}
        />
      );
      expect(screen.getByText('路径规则数：1')).toBeInTheDocument();

      await user.click(screen.getByRole('switch', { name: '启用 Alist Main Alist' }));
      expect(onToggle).toHaveBeenCalledWith(0, false);
      await user.click(screen.getByRole('button', { name: '测试' }));
      expect(onTest).toHaveBeenCalledWith(target);
      await user.click(screen.getByRole('button', { name: '编辑' }));
      expect(onEdit).toHaveBeenCalledWith(0, target);
      await user.click(screen.getByRole('button', { name: '删除 Alist Main Alist' }));
      expect(onDelete).toHaveBeenCalledWith(0, target);

      const axeResults = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(axeResults.violations).toEqual([]);
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });
});
