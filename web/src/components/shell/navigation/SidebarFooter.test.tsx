import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { SidebarFooter } from './SidebarFooter';

describe('SidebarFooter', () => {
  it('renders mobile theme toggle and logout controls and invokes callbacks', async () => {
    const user = userEvent.setup();
    const onToggleDark = vi.fn();
    const onLogout = vi.fn();
    const onSelectTab = vi.fn();

    const { rerender } = render(
      <SidebarFooter
        scope="mobile"
        dark={false}
        onToggleDark={onToggleDark}
        authEnabled
        onLogout={onLogout}
        onSelectTab={onSelectTab}
      />
    );

    const darkBtn = screen.getByRole('button', { name: '切换深色' });
    await user.click(darkBtn);
    expect(onToggleDark).toHaveBeenCalledTimes(1);

    const logoutBtn = screen.getByRole('button', { name: '退出登录' });
    await user.click(logoutBtn);
    expect(onSelectTab).toHaveBeenCalledTimes(1);
    expect(onLogout).toHaveBeenCalledTimes(1);

    rerender(
      <SidebarFooter
        scope="mobile"
        dark
        onToggleDark={onToggleDark}
        authEnabled={false}
        onLogout={onLogout}
      />
    );

    expect(screen.getByRole('button', { name: '切换浅色' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '退出登录' })).not.toBeInTheDocument();

    rerender(
      <SidebarFooter
        scope="desktop"
        dark={false}
        onToggleDark={onToggleDark}
        authEnabled
        onLogout={onLogout}
      />
    );

    expect(screen.queryByRole('button', { name: '切换深色' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '退出登录' })).not.toBeInTheDocument();

    rerender(<SidebarFooter scope="mobile" authEnabled onLogout={onLogout} />);

    expect(screen.queryByRole('button', { name: /切换/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '退出登录' })).toBeInTheDocument();
  });
});
