import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../../api/auth';
import { getToasts } from '../../../stores/toastStore';
import type { UpdateStatusSnapshot } from '../../../types/config';
import * as clipboardUtils from '../../../utils/clipboard';
import { useSystemUpdateActions } from './useSystemUpdateActions';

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

describe('useSystemUpdateActions', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('handles update checks for available update, up-to-date, and error states', async () => {
    const setStatus = vi.fn();
    const loadStatus = vi.fn().mockResolvedValue(undefined);
    const startRestartPolling = vi.fn();

    const checkSpy = vi
      .spyOn(authApi, 'checkUpdate')
      .mockResolvedValueOnce(
        makeSnapshot({
          latest: {
            channel: 'stable',
            latest_version: 'v0.3.4',
            latest_commit: '1234567',
            has_update: true,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.4',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })
      )
      .mockResolvedValueOnce(makeSnapshot({ current_version: '0.3.4', latest: null }))
      .mockRejectedValueOnce(new Error('network down'));

    const { result } = renderHook(() =>
      useSystemUpdateActions({
        channel: 'stable',
        status: makeSnapshot(),
        setStatus,
        loadStatus,
        startRestartPolling,
      })
    );

    await act(async () => {
      await result.current.handleCheck();
    });
    expect(checkSpy).toHaveBeenCalledWith('stable');
    expect(setStatus).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '发现新版本 v0.3.4' })
    );

    await act(async () => {
      await result.current.handleCheck();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '当前已是最新版本（v0.3.4）' })
    );

    await act(async () => {
      await result.current.handleCheck();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'network down' })
    );
    expect(result.current.checking).toBe(false);
  });

  it('gates compose drift, dispatches restart polling or status reload, and handles copy errors', async () => {
    const setStatus = vi.fn();
    const loadStatus = vi.fn().mockResolvedValue(undefined);
    const startRestartPolling = vi.fn();

    vi.spyOn(authApi, 'applyUpdate')
      .mockResolvedValueOnce({
        started: true,
        will_restart: true,
        capability: 'docker_socket',
        target_version: 'v0.3.4',
        message: '已触发重启更新',
      })
      .mockResolvedValueOnce({
        started: false,
        will_restart: false,
        capability: 'docker_socket',
        target_version: 'v0.3.4',
        message: '等待镜像构建',
      })
      .mockRejectedValueOnce(new Error('apply failed'));

    const copySpy = vi
      .spyOn(clipboardUtils, 'copyToClipboard')
      .mockResolvedValueOnce(true)
      .mockResolvedValueOnce(false);

    const { result } = renderHook(() =>
      useSystemUpdateActions({
        channel: 'dev',
        status: makeSnapshot({
          boot_id: 'boot-1',
          compose_drift_warning: '需要确认跨通道更新',
          manual_command: 'docker compose pull',
        }),
        setStatus,
        loadStatus,
        startRestartPolling,
      })
    );

    await act(async () => {
      await result.current.handleApply(false);
    });
    expect(result.current.confirmDrift).toBe(true);
    expect(startRestartPolling).not.toHaveBeenCalled();

    await act(async () => {
      await result.current.handleApply(true);
    });
    expect(result.current.confirmDrift).toBe(false);
    expect(startRestartPolling).toHaveBeenCalledWith('boot-1');

    await act(async () => {
      await result.current.handleApply(true);
    });
    expect(loadStatus).toHaveBeenCalledWith('dev');

    await act(async () => {
      await result.current.handleApply(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'apply failed' })
    );
    expect(result.current.applying).toBe(false);

    await act(async () => {
      await result.current.handleCopyCommand();
    });
    expect(copySpy).toHaveBeenCalledWith('docker compose pull');

    await act(async () => {
      await result.current.handleCopyCommand();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '复制失败，请手动选中复制' })
    );
  });

  it('does nothing when handleCopyCommand is invoked without manual_command', async () => {
    const copySpy = vi.spyOn(clipboardUtils, 'copyToClipboard');

    const { result } = renderHook(() =>
      useSystemUpdateActions({
        channel: 'stable',
        status: makeSnapshot({ manual_command: null }),
        setStatus: vi.fn(),
        loadStatus: vi.fn().mockResolvedValue(undefined),
        startRestartPolling: vi.fn(),
      })
    );

    await act(async () => {
      await result.current.handleCopyCommand();
    });

    expect(copySpy).not.toHaveBeenCalled();
  });

  it('ignores stale checkUpdate results after channel switch and blocks overlapping checks', async () => {
    let resolveCheck!: (snap: UpdateStatusSnapshot) => void;
    const checkSpy = vi.spyOn(authApi, 'checkUpdate').mockImplementation(
      () =>
        new Promise<UpdateStatusSnapshot>((resolve) => {
          resolveCheck = resolve;
        })
    );
    const setStatus = vi.fn();

    const { result, rerender } = renderHook(
      ({ channel }: { channel: 'stable' | 'dev' }) =>
        useSystemUpdateActions({
          channel,
          status: makeSnapshot(),
          setStatus,
          loadStatus: vi.fn().mockResolvedValue(undefined),
          startRestartPolling: vi.fn(),
        }),
      { initialProps: { channel: 'stable' as 'stable' | 'dev' } }
    );

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.handleCheck();
      p2 = result.current.handleCheck();
    });
    expect(checkSpy).toHaveBeenCalledTimes(1);

    // Switch channel before the stable check settles
    rerender({ channel: 'dev' });

    await act(async () => {
      resolveCheck(makeSnapshot({ current_version: '0.1.0-stale' }));
      await Promise.all([p1, p2]);
    });

    expect(setStatus).not.toHaveBeenCalled();
    expect(result.current.checking).toBe(false);
  });

  it('ignores stale checkUpdate after stable -> dev -> stable bounce and suppresses apply side effects after unmount', async () => {
    let resolveCheck!: (snap: UpdateStatusSnapshot) => void;
    vi.spyOn(authApi, 'checkUpdate').mockImplementation(
      () =>
        new Promise<UpdateStatusSnapshot>((resolve) => {
          resolveCheck = resolve;
        })
    );
    let resolveApply!: (res: {
      started: boolean;
      will_restart: boolean;
      capability: 'docker_socket';
      target_version: string;
      message: string;
    }) => void;
    vi.spyOn(authApi, 'applyUpdate').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveApply = resolve;
        })
    );

    const setStatus = vi.fn();
    const startRestartPolling = vi.fn();

    const { result, rerender, unmount } = renderHook(
      ({ channel }: { channel: 'stable' | 'dev' }) =>
        useSystemUpdateActions({
          channel,
          status: makeSnapshot({ boot_id: 'boot-1' }),
          setStatus,
          loadStatus: vi.fn().mockResolvedValue(undefined),
          startRestartPolling,
        }),
      { initialProps: { channel: 'stable' as 'stable' | 'dev' } }
    );

    let checkPromise!: Promise<void>;
    act(() => {
      checkPromise = result.current.handleCheck();
    });

    // Bounce channel away and back before the first request settles
    rerender({ channel: 'dev' });
    rerender({ channel: 'stable' });

    await act(async () => {
      resolveCheck(makeSnapshot({ current_version: '0.1.0-bounced-stale' }));
      await checkPromise;
    });
    expect(setStatus).not.toHaveBeenCalled();

    // Start apply and unmount before it settles
    let applyPromise!: Promise<void>;
    act(() => {
      applyPromise = result.current.handleApply(true);
    });
    unmount();

    await act(async () => {
      resolveApply({
        started: true,
        will_restart: true,
        capability: 'docker_socket',
        target_version: 'v0.3.4',
        message: 'should not toast after unmount',
      });
      await applyPromise;
    });
    expect(startRestartPolling).not.toHaveBeenCalled();
  });

  it('still starts restart polling if channel changes while applyUpdate is in flight', async () => {
    let resolveApply!: (res: {
      started: boolean;
      will_restart: boolean;
      capability: 'docker_socket';
      target_version: string;
      message: string;
    }) => void;
    vi.spyOn(authApi, 'applyUpdate').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveApply = resolve;
        })
    );
    const startRestartPolling = vi.fn();

    const { result, rerender } = renderHook(
      ({ channel }: { channel: 'stable' | 'dev' }) =>
        useSystemUpdateActions({
          channel,
          status: makeSnapshot({ boot_id: 'boot-2' }),
          setStatus: vi.fn(),
          loadStatus: vi.fn().mockResolvedValue(undefined),
          startRestartPolling,
        }),
      { initialProps: { channel: 'stable' as 'stable' | 'dev' } }
    );

    let applyPromise!: Promise<void>;
    act(() => {
      applyPromise = result.current.handleApply(true);
    });

    // Change channel while applyUpdate is still in flight
    rerender({ channel: 'dev' });

    await act(async () => {
      resolveApply({
        started: true,
        will_restart: true,
        capability: 'docker_socket',
        target_version: 'v0.3.4',
        message: '已触发重启更新',
      });
      await applyPromise;
    });

    expect(startRestartPolling).toHaveBeenCalledWith('boot-2');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已触发重启更新' })
    );
  });
});
