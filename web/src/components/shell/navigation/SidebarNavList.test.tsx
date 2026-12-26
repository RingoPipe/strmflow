import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { buildNavGroups } from '../navConfig';
import { SidebarNavList } from './SidebarNavList';

describe('SidebarNavList', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders spring pill overlay when active button has non-zero geometry and handles navigation', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    const onSelectTab = vi.fn();

    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (
      this: HTMLElement
    ) {
      if (this.tagName === 'NAV') {
        return {
          top: 10,
          left: 0,
          width: 220,
          height: 500,
          right: 220,
          bottom: 510,
          x: 0,
          y: 10,
          toJSON: () => ({}),
        } as DOMRect;
      }
      if (this.tagName === 'BUTTON') {
        return {
          top: 50,
          left: 10,
          width: 196,
          height: 36,
          right: 206,
          bottom: 86,
          x: 10,
          y: 50,
          toJSON: () => ({}),
        } as DOMRect;
      }
      return {
        top: 0,
        left: 0,
        width: 0,
        height: 0,
        right: 0,
        bottom: 0,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      } as DOMRect;
    });

    const navGroups = buildNavGroups({ accounts: 2, drives: 0, tasks: 3, approvals: 0 });
    const { container } = render(
      <SidebarNavList
        scope="desktop"
        navGroupIdBase="nav-test"
        navGroups={navGroups}
        activeTab="tasks"
        hasUnsavedChanges
        onNavigate={onNavigate}
        onSelectTab={onSelectTab}
      />
    );

    const activeBtn = screen.getByRole('button', { name: /同步任务/ });
    expect(activeBtn).toHaveAttribute('aria-current', 'page');
    expect(screen.getByTestId('sidebar-unsaved-dot')).toBeInTheDocument();
    expect(activeBtn).toHaveTextContent('（有未保存的修改）');
    expect(activeBtn).toHaveTextContent('3');

    const pillOverlay = container.querySelector('nav > div[aria-hidden="true"]');
    expect(pillOverlay).not.toBeNull();
    expect(pillOverlay).toHaveStyle({
      width: '196px',
      height: '36px',
      transform: 'translate3d(10px, 40px, 0)',
    });

    await user.click(screen.getByRole('button', { name: /仪表盘/ }));
    expect(onNavigate).toHaveBeenCalledWith('dashboard');
    expect(onSelectTab).toHaveBeenCalledTimes(1);
  });
});
