import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../api/auth';
import { getToasts } from '../../stores/toastStore';
import type { UpdateConfig, UpdateStatusSnapshot } from '../../types/config';
import { useSystemUpdate } from './useSystemUpdate';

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

describe('useSystemUpdate', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('loads status on mount, reloads when channel changes, and surfaces errors via toast', async () => {
    const statusSpy = vi
      .spyOn(authApi, 'getUpdateStatus')
      .mockResolvedValueOnce(makeSnapshot({ current_version: '0.3.3' }))
      .mockRejectedValueOnce(new Error('update status failed'));

    const { result, rerender } = renderHook(
      ({ channel }: { channel: UpdateConfig['channel'] }) => useSystemUpdate(channel),
      { initialProps: { channel: 'auto' as UpdateConfig['channel'] } }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });
    expect(statusSpy).toHaveBeenCalledWith(expect.objectContaining({ channel: 'auto' }));
    expect(result.current.status?.current_version).toBe('0.3.3');

    rerender({ channel: 'dev' });

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'update status failed' })
      );
    });
    expect(statusSpy).toHaveBeenLastCalledWith(expect.objectContaining({ channel: 'dev' }));
  });

  it('resets confirmDrift when channel changes', async () => {
    vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
      makeSnapshot({ compose_drift_warning: 'compose drift warning' })
    );

    const { result, rerender } = renderHook(
      ({ channel }: { channel: UpdateConfig['channel'] }) => useSystemUpdate(channel),
      { initialProps: { channel: 'dev' as UpdateConfig['channel'] } }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    await act(async () => {
      await result.current.handleApply(false);
    });
    expect(result.current.confirmDrift).toBe(true);

    rerender({ channel: 'stable' });
    expect(result.current.confirmDrift).toBe(false);
    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });
  });
});
