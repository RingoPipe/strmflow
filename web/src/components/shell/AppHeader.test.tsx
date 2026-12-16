import { createRef } from 'react';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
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
    onToggleDark: vi.fn(),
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
    expect(screen.getByRole('heading', { level: 1, name: '同步任务' })).toBeInTheDocument();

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
    const themeBtn = screen.getByRole('button', { name: '切换深色主题' });
    expect(themeBtn).toHaveTextContent('深色');
    await user.click(themeBtn);
    expect(props.onToggleDark).toHaveBeenCalledTimes(1);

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

    const approvalsBtn = screen.getByRole('button', { name: '待办审批 (4)' });
    await user.click(approvalsBtn);
    expect(props.onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    const themeBtn = screen.getByRole('button', { name: '切换浅色主题' });
    expect(themeBtn).toHaveTextContent('浅色');
    await user.click(themeBtn);
    expect(props.onToggleDark).toHaveBeenCalledTimes(1);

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

  it('opens the 4-theme preset menu via PopoverMenu with exit transition and arrow-key navigation', async () => {
    const user = userEvent.setup();
    const onSelectTheme = vi.fn();
    renderHeader({
      theme: 'fog-light',
      onSelectTheme,
    });

    await user.click(screen.getByRole('button', { name: /选择主题配色/ }));

    const menu = screen.getByRole('menu', { name: '界面主题配色' });
    expect(menu.className).toContain('animate-popover-in');
    expect(menu.className).toContain('animate-popover-out');

    const fogItem = screen.getByRole('menuitemradio', { name: '浅灰白' });
    const mistItem = screen.getByRole('menuitemradio', { name: '柔雾白' });
    const graphiteItem = screen.getByRole('menuitemradio', { name: '石墨暗' });

    expect(fogItem).toHaveAttribute('aria-checked', 'true');
    expect(graphiteItem).toHaveAttribute('aria-checked', 'false');
    expect(fogItem).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(mistItem).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(fogItem).toHaveFocus();

    await user.click(graphiteItem);
    expect(onSelectTheme).toHaveBeenCalledWith('soft-graphite');
  });
});
