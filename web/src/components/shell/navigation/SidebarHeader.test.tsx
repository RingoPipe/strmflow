import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import * as Dialog from '@radix-ui/react-dialog';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../../api/auth';
import { SidebarHeader } from './SidebarHeader';

describe('SidebarHeader', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('shows update indicator when a newer version is available and opens update settings on click', async () => {
    const user = userEvent.setup();
    vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue({
      current_version: '0.3.3',
      latest: {
        has_update: true,
        latest_version: '0.3.4',
      },
    } as Awaited<ReturnType<typeof authApi.getUpdateStatus>>);

    const onNavigate = vi.fn();
    const onSelectTab = vi.fn();
    const eventSpy = vi.fn();
    window.addEventListener('strmflow:open-settings-section', eventSpy);

    try {
      render(
        <Dialog.Root open>
          <SidebarHeader onNavigate={onNavigate} onSelectTab={onSelectTab} />
        </Dialog.Root>
      );

      const badge = await screen.findByTitle('发现新版本 0.3.4，点击前往版本与系统更新');
      expect(badge).toHaveTextContent('v0.3.3');
      expect(screen.getByLabelText('有可用更新')).toBeInTheDocument();

      await user.click(badge);
      expect(onNavigate).toHaveBeenCalledWith('settings');
      expect(onSelectTab).toHaveBeenCalledTimes(1);
      await waitFor(() => {
        expect(eventSpy).toHaveBeenCalledTimes(1);
      });
    } finally {
      window.removeEventListener('strmflow:open-settings-section', eventSpy);
    }
  });

  it('aborts in-flight update status probe when unmounted', () => {
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(authApi, 'getUpdateStatus').mockImplementation((opts) => {
      capturedSignal = opts?.signal;
      return new Promise(() => {});
    });

    const { unmount } = render(<SidebarHeader onNavigate={vi.fn()} />);
    expect(capturedSignal?.aborted).toBe(false);
    unmount();
    expect(capturedSignal?.aborted).toBe(true);
  });
});
