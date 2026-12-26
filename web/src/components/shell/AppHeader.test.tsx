import { createRef, useState } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ThemeId } from '../../hooks/useTheme';
import { setOverviewSnapshot } from '../../stores/overviewStore';
import { resetPageSubTitleForTest, setPageSubTitle } from '../../stores/pageTitleStore';
import { makeOverview } from '../../test/fixtures';
import { AppHeader } from './AppHeader';

function renderHeader(overrides: Partial<React.ComponentProps<typeof AppHeader>> = {}) {
  const props: React.ComponentProps<typeof AppHeader> = {
    activeNavGroup: 'STRM 同步',
    activeNavLabel: '同步任务',
    mobileNavOpen: false,
    onOpenMobileNav: vi.fn(),
    mobileMenuBtnRef: createRef<HTMLButtonElement>(),
    approvalCount: 0,
    onOpenApprovalsModal: vi.fn(),
    driveCount: 3,
    taskCount: 8,
    dark: false,
    onSelectTheme: vi.fn(),
    onToggleDark: vi.fn(),
    onOpenCommandPalette: vi.fn(),
    authEnabled: false,
    onLogout: vi.fn(),
    ...overrides,
  };

  return {
    ...render(
      <>
        <AppHeader {...props} />
        {props.mobileNavOpen && <div id="mobile-nav-drawer" />}
      </>
    ),
    props,
  };
}

describe('AppHeader', () => {
  it('renders banner landmark, heading, status metrics fallback, mobile nav trigger, and theme toggle', async () => {
    const user = userEvent.setup();
    const { container, props } = renderHeader();

    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.getByText('STRM 同步')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 1 })).not.toBeInTheDocument();
    const activeRouteLabel = screen.getByText('同步任务');
    expect(activeRouteLabel.tagName).toBe('SPAN');
    expect(activeRouteLabel).toHaveAttribute('aria-current', 'page');

    // Overview store is null -> enabled_tasks falls back to 0 and uptime falls back to '-'
    expect(screen.getByText('0/8')).toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('3')).toBeInTheDocument();

    // Mobile menu button attributes & handler
    const menuBtn = screen.getByRole('button', { name: '打开导航菜单' });
    expect(menuBtn).toHaveAttribute('aria-expanded', 'false');
    expect(menuBtn).toHaveAttribute('aria-controls', 'mobile-nav-drawer');
    expect(props.mobileMenuBtnRef.current).toBe(menuBtn);
    await user.click(menuBtn);
    expect(props.onOpenMobileNav).toHaveBeenCalledTimes(1);

    // Light mode shows button to switch to dark mode
    const themeBtn = screen.getByRole('button', { name: /^切深色\s*主题$/ });
    expect(themeBtn).not.toHaveAttribute('aria-label');
    expect(themeBtn).toHaveTextContent('切深色');
    await user.click(themeBtn);
    expect(props.onToggleDark).toHaveBeenCalledTimes(1);

    // Command palette and theme switcher derive accessible names from DOM text
    const cmdBtn = screen.getByRole('button', { name: '跳转或执行命令...' });
    expect(cmdBtn).not.toHaveAttribute('aria-label');
    expect(cmdBtn).toHaveAttribute('aria-haspopup', 'dialog');
    expect(cmdBtn).toHaveAttribute('aria-keyshortcuts', 'Meta+K Control+K');
    expect(cmdBtn.querySelector('kbd')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.getByRole('group', { name: '系统状态概览' })).toBeInTheDocument();
    await user.click(cmdBtn);
    expect(props.onOpenCommandPalette).toHaveBeenCalledTimes(1);

    const themeMenuBtn = screen.getByRole('button', { name: /^浅灰白\s*，选择主题配色$/ });
    expect(themeMenuBtn).not.toHaveAttribute('aria-label');

    // Approvals and logout buttons are omitted when counts/auth are off
    expect(screen.queryByRole('button', { name: /待确认删除/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '退出登录' })).not.toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders overview metrics, pending approvals action, dark mode label, and logout action', async () => {
    const user = userEvent.setup();
    setOverviewSnapshot(makeOverview({ enabled_tasks: 5, uptime_display: '3d 4h' }));

    const { container, props } = renderHeader({
      mobileNavOpen: true,
      approvalCount: 4,
      driveCount: 6,
      taskCount: 10,
      dark: true,
      authEnabled: true,
    });

    expect(screen.getByRole('button', { name: '打开导航菜单' })).toHaveAttribute(
      'aria-expanded',
      'true'
    );
    expect(screen.getByText('6')).toBeInTheDocument();
    expect(screen.getByText('5/10')).toBeInTheDocument();
    expect(screen.getByText('3d 4h')).toBeInTheDocument();

    const approvalsBtn = screen.getByRole('button', { name: '待办审批 4' });
    expect(approvalsBtn).not.toHaveAttribute('aria-label');
    expect(approvalsBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    expect(screen.getByText('待办审批')).toHaveClass('sr-only', 'sm:not-sr-only');
    await user.click(approvalsBtn);
    expect(props.onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    const themeBtn = screen.getByRole('button', { name: /^切浅色\s*主题$/ });
    expect(themeBtn).not.toHaveAttribute('aria-label');
    expect(themeBtn).toHaveTextContent('切浅色');
    await user.click(themeBtn);
    expect(props.onToggleDark).toHaveBeenCalledTimes(1);

    expect(screen.getByRole('button', { name: /^石墨暗\s*，选择主题配色$/ })).toBeInTheDocument();

    const logoutBtn = screen.getByRole('button', { name: '退出登录' });
    await user.click(logoutBtn);
    expect(props.onLogout).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders BrandLogo and synced sub-page title in header breadcrumb', () => {
    setPageSubTitle('媒体增删明细');
    const { container } = renderHeader({
      activeNavGroup: 'STRM 同步',
      activeNavLabel: '执行记录',
    });

    expect(container.querySelector('svg[data-brand-icon]')).not.toBeNull();
    expect(screen.getByText('媒体增删明细')).toBeInTheDocument();
    act(() => {
      resetPageSubTitleForTest();
    });
  });

  it('opens the 4-theme preset menu via PopoverMenu with checked-item focus, keyboard navigation, and focus restoration', async () => {
    const user = userEvent.setup();
    const onSelectTheme = vi.fn();
    renderHeader({
      theme: 'soft-graphite',
      dark: true,
      onSelectTheme,
    });

    const trigger = screen.getByRole('button', { name: /^石墨暗\s*，选择主题配色$/ });
    trigger.focus();
    await user.keyboard('{Enter}');

    const menu = screen.getByRole('menu', { name: '界面主题配色' });
    expect(menu.className).toContain('animate-popover-in');
    expect(menu.className).toContain('animate-popover-out');

    const fogItem = screen.getByRole('menuitemradio', { name: '浅灰白' });
    const carbonItem = screen.getByRole('menuitemradio', { name: '深邃炭' });
    const graphiteItem = screen.getByRole('menuitemradio', { name: '石墨暗' });

    expect(graphiteItem).toHaveAttribute('aria-checked', 'true');
    expect(fogItem).toHaveAttribute('aria-checked', 'false');
    expect(graphiteItem).toHaveFocus();

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.keyboard('{ArrowDown}');
    expect(fogItem).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(graphiteItem).toHaveFocus();
    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(trigger).toHaveFocus();
    });

    await user.keyboard('{Enter}');
    expect(screen.getByRole('menuitemradio', { name: '石墨暗' })).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(screen.getByRole('menuitemradio', { name: '深邃炭' })).toHaveFocus();
    await user.keyboard('{Enter}');

    expect(onSelectTheme).toHaveBeenCalledWith('carbon-dark');
    expect(carbonItem).not.toBeInTheDocument();
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });
  });

  it('restores focus to the theme trigger after selecting a theme during a View Transition', async () => {
    const user = userEvent.setup();
    const startViewTransition = vi.fn((cb: () => void) => {
      cb();
      return { finished: Promise.resolve() };
    });
    const originalDescriptor = Object.getOwnPropertyDescriptor(document, 'startViewTransition');
    Object.defineProperty(document, 'startViewTransition', {
      configurable: true,
      writable: true,
      value: startViewTransition,
    });

    function StatefulHeader() {
      const [theme, setTheme] = useState<ThemeId>('fog-light');
      const handleSelectTheme = (next: ThemeId) => {
        startViewTransition(() => {
          setTheme(next);
        });
      };
      return (
        <AppHeader
          activeNavGroup="STRM 同步"
          activeNavLabel="同步任务"
          mobileNavOpen={false}
          onOpenMobileNav={vi.fn()}
          mobileMenuBtnRef={createRef<HTMLButtonElement>()}
          approvalCount={0}
          onOpenApprovalsModal={vi.fn()}
          driveCount={3}
          taskCount={8}
          dark={theme === 'carbon-dark' || theme === 'soft-graphite'}
          theme={theme}
          onSelectTheme={handleSelectTheme}
          onToggleDark={vi.fn()}
          onOpenCommandPalette={vi.fn()}
          authEnabled={false}
          onLogout={vi.fn()}
        />
      );
    }

    try {
      render(<StatefulHeader />);
      const trigger = screen.getByRole('button', { name: /^浅灰白\s*，选择主题配色$/ });
      trigger.focus();
      await user.keyboard('{Enter}');

      await user.keyboard('{ArrowDown}');
      await user.keyboard('{Enter}');

      expect(startViewTransition).toHaveBeenCalledTimes(1);
      await waitFor(() => {
        expect(screen.queryByRole('menu')).not.toBeInTheDocument();
        expect(screen.getByRole('button', { name: /^柔雾白\s*，选择主题配色$/ })).toHaveFocus();
      });
    } finally {
      if (originalDescriptor) {
        Object.defineProperty(document, 'startViewTransition', originalDescriptor);
      } else {
        Reflect.deleteProperty(document, 'startViewTransition');
      }
    }
  });

  it('supports system theme mode display and selecting 跟随系统 in the theme menu', async () => {
    const user = userEvent.setup();
    const onSelectTheme = vi.fn();
    const onSelectSystemTheme = vi.fn();
    renderHeader({
      theme: 'soft-graphite',
      themeMode: 'system',
      dark: true,
      onSelectTheme,
      onSelectSystemTheme,
    });

    const trigger = screen.getByRole('button', { name: /^自动 · 石墨暗\s*，选择主题配色$/ });
    await user.click(trigger);

    const menu = screen.getByRole('menu', { name: '界面主题配色' });
    const items = screen.getAllByRole('menuitemradio');
    expect(items).toHaveLength(5);

    const systemItem = screen.getByRole('menuitemradio', { name: /跟随系统/ });
    const graphiteItem = screen.getByRole('menuitemradio', { name: '石墨暗' });
    expect(systemItem).toHaveAttribute('aria-checked', 'true');
    expect(graphiteItem).toHaveAttribute('aria-checked', 'false');

    const results = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.click(graphiteItem);
    expect(onSelectTheme).toHaveBeenCalledWith('soft-graphite');

    await user.click(trigger);
    await user.click(screen.getByRole('menuitemradio', { name: /跟随系统/ }));
    expect(onSelectSystemTheme).toHaveBeenCalledTimes(1);
  });

  it('displays the OS-resolved systemTheme preset beside 跟随系统 in fixed mode and hides the badge when omitted', async () => {
    const user = userEvent.setup();
    const { rerender } = renderHeader({
      theme: 'carbon-dark',
      themeMode: 'fixed',
      systemTheme: 'mist-light',
      dark: true,
      onSelectTheme: vi.fn(),
      onSelectSystemTheme: vi.fn(),
    });

    await user.click(screen.getByRole('button', { name: /^深邃炭\s*，选择主题配色$/ }));
    const systemItem = screen.getByRole('menuitemradio', { name: /跟随系统/ });
    expect(systemItem).toHaveTextContent('柔雾白');
    expect(systemItem).not.toHaveTextContent('深邃炭');
    expect(systemItem).toHaveAttribute('aria-checked', 'false');

    await user.keyboard('{Escape}');

    rerender(
      <AppHeader
        activeNavGroup="STRM 同步"
        activeNavLabel="同步任务"
        mobileNavOpen={false}
        onOpenMobileNav={vi.fn()}
        mobileMenuBtnRef={createRef<HTMLButtonElement>()}
        approvalCount={0}
        onOpenApprovalsModal={vi.fn()}
        driveCount={3}
        taskCount={8}
        dark={true}
        theme="carbon-dark"
        themeMode="fixed"
        onSelectTheme={vi.fn()}
        onSelectSystemTheme={vi.fn()}
        onToggleDark={vi.fn()}
        onOpenCommandPalette={vi.fn()}
        authEnabled={false}
        onLogout={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: /^深邃炭\s*，选择主题配色$/ }));
    const omittedSystemItem = screen.getByRole('menuitemradio', { name: /跟随系统/ });
    expect(omittedSystemItem).toHaveTextContent('跟随系统');
    expect(omittedSystemItem).not.toHaveTextContent('深邃炭');
    expect(omittedSystemItem).not.toHaveTextContent('柔雾白');
    expect(omittedSystemItem).not.toHaveTextContent('浅灰白');
  });
});
