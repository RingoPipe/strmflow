import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { UpdateStatusSnapshot } from '../../types/config';
import { SystemUpdateStatusCard } from './SystemUpdateStatusCard';

function makeSnapshot(overrides: Partial<UpdateStatusSnapshot> = {}): UpdateStatusSnapshot {
  return {
    current_version: '0.3.3',
    current_commit: '958231e',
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
    ...overrides,
  };
}

describe('SystemUpdateStatusCard', () => {
  it('renders up-to-date release status, target image diff, and last_error banner', () => {
    render(
      <SystemUpdateStatusCard
        status={makeSnapshot({
          current_commit: 'unknown',
          target_image: 'ghcr.io/ringopipe/strmflow:dev',
          last_error: 'network timeout',
          latest: {
            channel: 'stable',
            latest_version: 'v0.3.3',
            latest_commit: '958231e',
            has_update: false,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.3',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })}
        loading={false}
        checking={false}
        applying={false}
        restarting={false}
        confirmDrift={false}
        onCheck={vi.fn()}
        onApply={vi.fn()}
        onCancelDrift={vi.fn()}
        onCopyCommand={vi.fn()}
      />
    );

    expect(screen.queryByText('unknown')).not.toBeInTheDocument();
    expect(screen.getByText(/目标镜像：ghcr\.io\/ringopipe\/strmflow:dev/)).toBeInTheDocument();
    expect(screen.getByText('已是最新：v0.3.3（stable）')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /查看发布页/ })).toBeInTheDocument();
    expect(screen.getByText(/最近一次检查\/更新异常：network timeout/)).toBeInTheDocument();
  });

  it('invokes onCancelDrift when canceling cross-channel drift confirmation', async () => {
    const user = userEvent.setup();
    const onCancelDrift = vi.fn();

    render(
      <SystemUpdateStatusCard
        status={makeSnapshot({
          compose_drift_warning: 'compose drift detected',
        })}
        loading={false}
        checking={false}
        applying={false}
        restarting={false}
        confirmDrift
        onCheck={vi.fn()}
        onApply={vi.fn()}
        onCancelDrift={onCancelDrift}
        onCopyCommand={vi.fn()}
      />
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onCancelDrift).toHaveBeenCalledTimes(1);
  });

  it('focuses cancel button on drift confirmation, dismisses with Escape, and omits unsafe release_url links', async () => {
    const user = userEvent.setup();
    const onCancelDrift = vi.fn();

    render(
      <SystemUpdateStatusCard
        status={makeSnapshot({
          compose_drift_warning: 'compose drift detected',
          latest: {
            channel: 'dev',
            latest_version: 'dev-1234567',
            latest_commit: '1234567',
            has_update: true,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'javascript:alert(1)',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })}
        loading={false}
        checking={false}
        applying={false}
        restarting={false}
        confirmDrift
        onCheck={vi.fn()}
        onApply={vi.fn()}
        onCancelDrift={onCancelDrift}
        onCopyCommand={vi.fn()}
      />
    );

    expect(screen.queryByRole('link', { name: /查看发布页/ })).not.toBeInTheDocument();
    const cancelBtn = screen.getByRole('button', { name: '取消' });
    expect(cancelBtn).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(onCancelDrift).toHaveBeenCalledTimes(1);
  });
});
