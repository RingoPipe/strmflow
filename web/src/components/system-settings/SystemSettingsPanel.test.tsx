import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { installFetchRouter, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../UiPrimitives';
import { SystemSettingsPanel } from './SystemSettingsPanel';

describe('SystemSettingsPanel', () => {
  afterEach(() => {
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it('renders semantic nav landmark, updates aria-current on click and custom event, exposes sr-only unsaved status, and passes axe', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/system/update/status': () => ({
        current_version: '0.3.3',
        current_commit: 'abc1234',
        current_channel: 'stable',
        effective_channel: 'stable',
        capability: 'docker_socket',
        can_self_update: true,
        in_docker: true,
        container_image: 'ghcr.io/ringopipe/strmflow:latest',
        target_image: 'ghcr.io/ringopipe/strmflow:latest',
        compose_drift_warning: null,
        pinned_tag_warning: null,
        manual_command: null,
        applying: false,
        last_error: null,
        latest: null,
      }),
    });

    const onSaveConfig = vi.fn().mockResolvedValue(undefined);
    const notify = vi.fn();

    const { container } = render(
      <ConfirmProvider>
        <SystemSettingsPanel config={makeConfig()} onSaveConfig={onSaveConfig} notify={notify} />
      </ConfirmProvider>
    );

    const nav = screen.getByRole('navigation', { name: '系统设置分组' });
    expect(nav.tagName).toBe('NAV');

    const authBtn = within(nav).getByRole('button', { name: '常规与访问鉴权' });
    const networkBtn = within(nav).getByRole('button', { name: '网络代理与限流' });
    const loggingBtn = within(nav).getByRole('button', { name: '日志文件策略' });

    expect(authBtn).toHaveAttribute('aria-current', 'page');
    expect(networkBtn).not.toHaveAttribute('aria-current');
    expect(loggingBtn).not.toHaveAttribute('aria-current');

    // Modify a field in the auth section to trigger the dirty indicator
    const usernameInput = screen.getByLabelText('管理员账号');
    await user.type(usernameInput, '_edited');

    const dirtyAuthBtn = within(nav).getByRole('button', {
      name: '常规与访问鉴权 （有未保存修改）',
    });
    expect(dirtyAuthBtn).toHaveAttribute('aria-current', 'page');
    const srOnlyMarker = within(dirtyAuthBtn).getByText('（有未保存修改）');
    expect(srOnlyMarker).toHaveClass('sr-only');
    const decorativeDot = dirtyAuthBtn.querySelector('[aria-hidden="true"]');
    expect(decorativeDot).toBeInTheDocument();

    // Switch section via click
    await user.click(networkBtn);
    expect(networkBtn).toHaveAttribute('aria-current', 'page');
    expect(dirtyAuthBtn).not.toHaveAttribute('aria-current');

    // Switch section via custom window event
    act(() => {
      window.dispatchEvent(
        new CustomEvent('strmflow:open-settings-section', { detail: 'logging' })
      );
    });
    expect(loggingBtn).toHaveAttribute('aria-current', 'page');
    expect(networkBtn).not.toHaveAttribute('aria-current');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
