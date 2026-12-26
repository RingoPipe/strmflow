import { useRef, useState } from 'react';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { ModuleTabKey } from '../../types/common';
import { setOverviewSnapshot } from '../../stores/overviewStore';
import { makeOverview } from '../../test/fixtures';
import { AppNavigation } from './AppNavigation';

interface NavigationHarnessProps {
  initialTab?: ModuleTabKey;
  initialMobileOpen?: boolean;
  hasUnsavedChanges?: boolean;
  accountCount?: number;
  driveCount?: number;
  taskCount?: number;
  approvalCount?: number;
  onNavigateSpy?: (tab: ModuleTabKey) => void;
}

function NavigationHarness({
  initialTab = 'dashboard',
  initialMobileOpen = false,
  hasUnsavedChanges = false,
  accountCount = 0,
  driveCount = 0,
  taskCount = 0,
  approvalCount = 0,
  onNavigateSpy,
}: NavigationHarnessProps) {
  const [activeTab, setActiveTab] = useState<ModuleTabKey>(initialTab);
  const [mobileNavOpen, setMobileNavOpen] = useState(initialMobileOpen);
  const mobileMenuBtnRef = useRef<HTMLButtonElement>(null);

  return (
    <div>
      <button
        ref={mobileMenuBtnRef}
        type="button"
        aria-label="打开导航菜单"
        aria-expanded={mobileNavOpen}
        aria-controls="mobile-nav-drawer"
        onClick={() => setMobileNavOpen(true)}
      >
        菜单
      </button>
      <AppNavigation
        activeTab={activeTab}
        hasUnsavedChanges={hasUnsavedChanges}
        onNavigate={(tab) => {
          setActiveTab(tab);
          onNavigateSpy?.(tab);
        }}
        mobileNavOpen={mobileNavOpen}
        onMobileNavOpenChange={setMobileNavOpen}
        mobileMenuBtnRef={mobileMenuBtnRef}
        accountCount={accountCount}
        driveCount={driveCount}
        taskCount={taskCount}
        approvalCount={approvalCount}
      />
    </div>
  );
}

describe('AppNavigation', () => {
  it('renders semantic navigation groups, updates aria-current on tab selection, and shows unsaved indicator', async () => {
    const user = userEvent.setup();
    const onNavigateSpy = vi.fn();
    setOverviewSnapshot(makeOverview({ total_indexed_nodes: 12345 }));

    const { container } = render(
      <NavigationHarness initialTab="dashboard" hasUnsavedChanges onNavigateSpy={onNavigateSpy} />
    );

    const nav = screen.getByRole('navigation', { name: '主导航' });
    const groups = within(nav).getAllByRole('group');
    expect(groups).toHaveLength(5);
    expect(within(nav).getAllByRole('list')).toHaveLength(5);

    // Group labels use full-opacity text-ink-muted without attenuation for light-theme contrast
    for (const group of groups) {
      const labelId = group.getAttribute('aria-labelledby');
      expect(labelId).toBeTruthy();
      const labelEl = document.getElementById(labelId!);
      expect(labelEl).toHaveClass('text-ink-muted');
      expect(labelEl).not.toHaveClass('text-ink-muted/85');
    }

    // Version badge meets light-theme contrast and >=24px target height
    const versionBadge = screen.getByTitle('查看版本与系统更新');
    expect(versionBadge).toHaveClass('text-ink-secondary', 'min-h-6', 'px-2', 'py-1');

    const dashboardBtn = within(nav).getByRole('button', { name: '仪表盘 （有未保存的修改）' });
    const workflowsBtn = within(nav).getByRole('button', { name: '工作流编排' });
    expect(dashboardBtn).toHaveAttribute('aria-current', 'page');
    expect(workflowsBtn).not.toHaveAttribute('aria-current');

    // Unsaved dot is decorative while sr-only text exposes dirty state only on the active tab
    const unsavedDot = within(dashboardBtn).getByTestId('sidebar-unsaved-dot');
    expect(unsavedDot).toHaveAttribute('aria-hidden', 'true');
    expect(within(dashboardBtn).getByText('（有未保存的修改）')).toHaveClass('sr-only');
    expect(within(workflowsBtn).queryByTestId('sidebar-unsaved-dot')).not.toBeInTheDocument();
    expect(within(workflowsBtn).queryByText('（有未保存的修改）')).not.toBeInTheDocument();

    // Displays formatted indexed nodes count from overviewStore
    expect(screen.getByText('已索引 12,345 节点')).toBeInTheDocument();

    // Selecting another tab calls onNavigate and moves aria-current="page" and unsaved status
    await user.click(workflowsBtn);
    expect(onNavigateSpy).toHaveBeenCalledWith('workflows');
    expect(workflowsBtn).toHaveAttribute('aria-current', 'page');
    expect(workflowsBtn).toHaveAccessibleName('工作流编排 （有未保存的修改）');
    expect(dashboardBtn).not.toHaveAttribute('aria-current');
    expect(dashboardBtn).toHaveAccessibleName('仪表盘');
    expect(within(workflowsBtn).getByTestId('sidebar-unsaved-dot')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('displays positive badge counts and omits zero badges', () => {
    const { rerender } = render(
      <NavigationHarness accountCount={3} driveCount={2} taskCount={7} approvalCount={4} />
    );

    const nav = screen.getByRole('navigation', { name: '主导航' });
    expect(within(nav).getByRole('button', { name: /账号授权/ })).toHaveTextContent('3');
    expect(within(nav).getByRole('button', { name: /网盘与目录树/ })).toHaveTextContent('2');
    expect(within(nav).getByRole('button', { name: /同步任务/ })).toHaveTextContent('7');
    expect(within(nav).getByRole('button', { name: /执行记录/ })).toHaveTextContent('4');

    rerender(<NavigationHarness accountCount={0} driveCount={0} taskCount={0} approvalCount={0} />);

    expect(within(nav).getByRole('button', { name: '账号授权' })).toHaveTextContent('账号授权');
    expect(within(nav).getByRole('button', { name: '网盘与目录树' })).toHaveTextContent(
      '网盘与目录树'
    );
    expect(within(nav).getByRole('button', { name: '同步任务' })).toHaveTextContent('同步任务');
    expect(within(nav).getByRole('button', { name: '执行记录' })).toHaveTextContent('执行记录');
  });

  it('opens and closes the mobile drawer, closes on tab selection, and restores focus to trigger on Escape', async () => {
    const user = userEvent.setup();
    const onNavigateSpy = vi.fn();

    render(
      <NavigationHarness initialTab="dashboard" accountCount={2} onNavigateSpy={onNavigateSpy} />
    );

    const triggerBtn = screen.getByRole('button', { name: '打开导航菜单' });
    await user.click(triggerBtn);

    const dialog = await screen.findByRole('dialog', { name: '导航菜单' });
    expect(dialog).toHaveAttribute('id', 'mobile-nav-drawer');
    expect(dialog).toHaveAttribute('aria-modal', 'true');

    // Audit open mobile drawer for accessibility violations
    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    // Pressing Escape closes the drawer and restores focus to the mobile menu trigger button
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '导航菜单' })).not.toBeInTheDocument();
    });
    expect(triggerBtn).toHaveFocus();

    // Re-open and close using the explicit close button
    await user.click(triggerBtn);
    const reopenedDialog = await screen.findByRole('dialog', { name: '导航菜单' });
    await user.click(within(reopenedDialog).getByRole('button', { name: '关闭导航菜单' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '导航菜单' })).not.toBeInTheDocument();
    });
    expect(triggerBtn).toHaveFocus();

    // Re-open and click a navigation item -> navigates and auto-closes drawer
    await user.click(triggerBtn);
    const thirdDialog = await screen.findByRole('dialog', { name: '导航菜单' });
    await user.click(within(thirdDialog).getByRole('button', { name: /账号授权/ }));
    expect(onNavigateSpy).toHaveBeenCalledWith('accounts');
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '导航菜单' })).not.toBeInTheDocument();
    });
  });

  it('supports keyboard Tab focus and Enter activation across navigation items', async () => {
    const user = userEvent.setup();
    const onNavigateSpy = vi.fn();

    render(<NavigationHarness initialTab="dashboard" onNavigateSpy={onNavigateSpy} />);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    const dashboardBtn = within(nav).getByRole('button', { name: '仪表盘' });
    const accountsBtn = within(nav).getByRole('button', { name: '账号授权' });

    dashboardBtn.focus();
    expect(dashboardBtn).toHaveFocus();

    await user.tab();
    expect(accountsBtn).toHaveFocus();

    await user.keyboard('{Enter}');
    expect(onNavigateSpy).toHaveBeenCalledWith('accounts');
    expect(accountsBtn).toHaveAttribute('aria-current', 'page');
  });

  it('supports ArrowDown, ArrowUp, Home, and End focus navigation across sidebar items', async () => {
    const user = userEvent.setup();
    render(<NavigationHarness initialTab="dashboard" />);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    const navButtons = within(nav).getAllByRole('button');
    expect(navButtons.length).toBeGreaterThan(2);

    navButtons[0].focus();
    await user.keyboard('{ArrowDown}');
    expect(navButtons[1]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(navButtons[0]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(navButtons[navButtons.length - 1]).toHaveFocus();

    await user.keyboard('{Home}');
    expect(navButtons[0]).toHaveFocus();

    await user.keyboard('{End}');
    expect(navButtons[navButtons.length - 1]).toHaveFocus();
  });
});
