import type { ReactNode } from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import type { AppConfig, RcloneTarget } from '../../types/config';
import { getToasts } from '../../stores/toastStore';
import { installFetchRouter, jsonResponse, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useRcloneTargetsState } from './useRcloneTargetsState';

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeRclone(overrides: Partial<RcloneTarget> = {}): RcloneTarget {
  return {
    id: 'rc-1',
    name: 'Main Rclone',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: '/vfs/refresh',
    username: 'admin',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('useRcloneTargetsState', () => {
  it('refreshes all Rclone targets with loading state and handles success and error', async () => {
    let resolveRefresh: ((value: { results: string[] }) => void) | undefined;
    let shouldFail = false;

    installFetchRouter({
      'POST /api/actions/rclone-full-refresh': () => {
        if (shouldFail) {
          return jsonResponse({ error: 'Rclone 刷新失败' }, 502);
        }
        return new Promise<{ results: string[] }>((resolve) => {
          resolveRefresh = resolve;
        });
      },
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const config = makeConfig({ rclone_targets: [makeRclone()] });

    const { result } = renderHook(() => useRcloneTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    expect(result.current.refreshingRclone).toBe(false);

    let refreshPromise: Promise<void> | undefined;
    act(() => {
      refreshPromise = result.current.refreshAllRclone();
    });
    expect(result.current.refreshingRclone).toBe(true);

    await act(async () => {
      resolveRefresh?.({ results: ['Main Rclone: OK', 'Edge Rclone: OK'] });
      await refreshPromise;
    });

    expect(result.current.refreshingRclone).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Main Rclone: OK | Edge Rclone: OK' })
    );

    shouldFail = true;
    await act(async () => {
      await result.current.refreshAllRclone();
    });
    expect(result.current.refreshingRclone).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Rclone 刷新失败' })
    );
  });

  it('validates fields, surfaces save errors, and handles toggle/test/delete flows', async () => {
    const user = userEvent.setup();
    let failTest = false;
    installFetchRouter({
      'POST /api/test/rclone': () =>
        failTest ? jsonResponse({ error: '连接拒绝' }, 502) : { message: 'RC 正常' },
    });

    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('保存 Rclone 失败'))
      .mockResolvedValue(undefined);
    const target = makeRclone();
    const config = makeConfig({ rclone_targets: [target] });

    const { result } = renderHook(() => useRcloneTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    act(() => result.current.openAddRclone());
    act(() => {
      result.current.setEditRc({
        idx: -1,
        item: makeRclone({ name: ' ', host: '' }),
      });
    });

    let saved = true;
    await act(async () => {
      saved = await result.current.saveRcloneItem();
    });
    expect(saved).toBe(false);
    expect(result.current.rcFieldErrors).toEqual({
      name: '请填写实例名称',
      host: '请填写 RC 地址',
    });

    act(() => result.current.openEditRclone(0, target));
    expect(result.current.editRc?.item).not.toBe(target);

    await act(async () => {
      saved = await result.current.saveRcloneItem();
    });
    expect(saved).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存 Rclone 失败' })
    );

    await act(async () => {
      saved = await result.current.saveRcloneItem();
    });
    expect(saved).toBe(true);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Rclone 实例已保存' })
    );

    await act(async () => {
      await result.current.toggleRclone(0, false);
      await result.current.testRclone(target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'RC 正常' })
    );

    failTest = true;
    await act(async () => {
      await result.current.testRclone(target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '连接拒绝' })
    );

    let pending: Promise<void> | undefined;
    act(() => {
      pending = result.current.deleteRclone(0, target);
    });
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await act(async () => {
      await pending;
    });

    const callsBeforeConfirm = onSaveConfig.mock.calls.length;
    act(() => {
      pending = result.current.deleteRclone(0, target);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await pending;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(callsBeforeConfirm + 1);
    expect(onSaveConfig.mock.calls[onSaveConfig.mock.calls.length - 1][0].rclone_targets).toEqual(
      []
    );
  });

  it('guards refreshAllRclone and testRclone against double submission and unmount', async () => {
    let resolveRefresh!: (val: { results: string[] }) => void;
    let resolveTest!: (val: { message: string }) => void;
    const calls = installFetchRouter({
      'POST /api/actions/rclone-full-refresh': () =>
        new Promise<{ results: string[] }>((resolve) => {
          resolveRefresh = resolve;
        }),
      'POST /api/test/rclone': () =>
        new Promise<{ message: string }>((resolve) => {
          resolveTest = resolve;
        }),
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const target = makeRclone();
    const config = makeConfig({ rclone_targets: [target] });

    const { result, unmount } = renderHook(() => useRcloneTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    let p1: Promise<void> | undefined;
    let p2: Promise<void> | undefined;
    act(() => {
      p1 = result.current.refreshAllRclone();
      p2 = result.current.refreshAllRclone();
    });
    expect(calls.filter((c) => c.url.includes('rclone-full-refresh'))).toHaveLength(1);

    let t1: Promise<void> | undefined;
    let t2: Promise<void> | undefined;
    act(() => {
      t1 = result.current.testRclone(target);
      t2 = result.current.testRclone(target);
    });
    expect(result.current.testingRclone).toBe(true);
    expect(calls.filter((c) => c.url.includes('/api/test/rclone'))).toHaveLength(1);

    unmount();
    resolveRefresh({ results: ['OK'] });
    resolveTest({ message: 'OK' });
    await act(async () => {
      await Promise.all([p1, p2, t1, t2]);
    });
  });

  it('rejects non-HTTP host URLs and aborts pending test when modal closes', async () => {
    let capturedSignal: AbortSignal | undefined;
    let resolveTest!: (val: { message: string }) => void;
    const testSpy = vi.spyOn(integrationsApi, 'testRclone').mockImplementation((_target, opts) => {
      capturedSignal = opts?.signal;
      return new Promise<{ message: string }>((resolve) => {
        resolveTest = resolve;
      });
    });

    try {
      const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
      const target = makeRclone();
      const config = makeConfig({ rclone_targets: [target] });
      const { result } = renderHook(() => useRcloneTargetsState({ config, onSaveConfig }), {
        wrapper,
      });

      act(() => {
        result.current.setEditRc({
          idx: -1,
          item: makeRclone({ host: 'ftp://127.0.0.1:5572' }),
        });
      });

      let saved = true;
      await act(async () => {
        saved = await result.current.saveRcloneItem();
      });
      expect(saved).toBe(false);
      expect(result.current.rcFieldErrors.host).toBe('请填写有效的 http:// 或 https:// 地址');
      expect(onSaveConfig).not.toHaveBeenCalled();

      let testPromise: Promise<void> | undefined;
      act(() => {
        testPromise = result.current.testRclone(target);
      });
      expect(result.current.testingRclone).toBe(true);
      expect(result.current.testingRcloneId).toBe(target.id);
      expect(capturedSignal?.aborted).toBe(false);

      act(() => {
        result.current.closeRcloneModal();
      });
      expect(result.current.editRc).toBeNull();
      expect(capturedSignal?.aborted).toBe(true);

      resolveTest({ message: 'late' });
      await act(async () => {
        await testPromise;
      });
      expect(result.current.testingRclone).toBe(false);
      expect(result.current.testingRcloneId).toBeNull();
    } finally {
      testSpy.mockRestore();
    }
  });
});
