import { createRef } from 'react';
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { resetPageSubTitleForTest, setPageSubTitle } from '../../../stores/pageTitleStore';
import { HeaderBreadcrumb } from './HeaderBreadcrumb';

describe('HeaderBreadcrumb', () => {
  afterEach(() => {
    act(() => {
      resetPageSubTitleForTest();
    });
  });

  it('renders group, current page label, mobile trigger attributes, and subtitle from store', async () => {
    const user = userEvent.setup();
    const onOpenMobileNav = vi.fn();
    const btnRef = createRef<HTMLButtonElement>();

    const { rerender } = render(
      <HeaderBreadcrumb
        activeNavGroup="媒体与同步"
        activeNavLabel="同步任务"
        mobileNavOpen={false}
        onOpenMobileNav={onOpenMobileNav}
        mobileMenuBtnRef={btnRef}
      />
    );

    const trigger = screen.getByRole('button', { name: '打开导航菜单' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(trigger).toHaveAttribute('aria-controls', 'mobile-nav-drawer');
    expect(btnRef.current).toBe(trigger);

    expect(screen.getByText('媒体与同步')).toBeInTheDocument();
    const activeLabel = screen.getByText('同步任务');
    expect(activeLabel).toHaveAttribute('aria-current', 'page');

    await user.click(trigger);
    expect(onOpenMobileNav).toHaveBeenCalledTimes(1);

    act(() => {
      setPageSubTitle('电影库详情');
    });
    expect(screen.getByText('电影库详情')).toBeInTheDocument();

    rerender(
      <HeaderBreadcrumb
        activeNavGroup="媒体与同步"
        activeNavLabel="同步任务"
        mobileNavOpen
        onOpenMobileNav={onOpenMobileNav}
        mobileMenuBtnRef={btnRef}
      />
    );
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
  });
});
