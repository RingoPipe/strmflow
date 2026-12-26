import type { ReactNode } from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import type { AlistTarget, AppConfig } from '../../types/config';
import { getToasts } from '../../stores/toastStore';
import { installFetchRouter, jsonResponse, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useAlistTargetsState } from './useAlistTargetsState';

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeAlist(overrides: Partial<AlistTarget> = {}): AlistTarget {
  return {
    id: 'al-1',
    name: 'Main Alist',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: 'secret-token',
    timeout_seconds: 60,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('useAlistTargetsState', () => {
  it('validates create and edit fields and reports save errors', async () => {
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('保存 Alist 失败'))
      .mockResolvedValueOnce(undefined);
    const existing = makeAlist({ token: '' });
    const config = makeConfig({ alist_targets: [existing] });

    const { result } = renderHook(() => useAlistTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    act(() => result.current.openAddAlist());
    expect(result.current.editAl?.idx).toBe(-1);

    // Blank required fields in create mode fail validation without saving
    act(() => {
      result.current.setEditAl({
        idx: -1,
        item: makeAlist({ name: '   ', host: '', token: '  ' }),
      });
    });

    let saved = true;
    await act(async () => {
      saved = await result.current.saveAlistItem();
    });
    expect(saved).toBe(false);
    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(result.current.alFieldErrors).toEqual({
      name: '请填写名称',
      host: '请填写 Alist 地址',
      token: '请填写管理 Token',
    });

    // Edit mode permits blank token to keep the existing server-stored value
    act(() => result.current.openEditAlist(0, existing));
    expect(result.current.editAl?.item).not.toBe(existing);

    await act(async () => {
      saved = await result.current.saveAlistItem();
    });
    expect(saved).toBe(false);
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存 Alist 失败' })
    );

    await act(async () => {
      saved = await result.current.saveAlistItem();
    });
    expect(saved).toBe(true);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Alist 实例已保存' })
    );
  });

  it('handles toggle, test connection success/error, and delete cancel/confirm', async () => {
    const user = userEvent.setup();
    let failTest = false;
    installFetchRouter({
      'POST /api/test/alist': () =>
        failTest ? jsonResponse({ error: 'Token 过期' }, 400) : { message: 'Alist 正常' },
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const target = makeAlist();
    const config = makeConfig({ alist_targets: [target] });

    const { result } = renderHook(() => useAlistTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    await act(async () => {
      await result.current.toggleAlist(0, false);
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(onSaveConfig.mock.calls[0][0].alist_targets[0].enabled).toBe(false);

    await act(async () => {
      await result.current.testAlist(target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Alist 正常' })
    );

    failTest = true;
    await act(async () => {
      await result.current.testAlist(target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Token 过期' })
    );

    // Canceling delete dialog leaves config untouched
    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteAlist(0, target);
    });
    expect(await screen.findByText('删除 Alist「Main Alist」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);

    // Confirming delete dialog removes target
    act(() => {
      deletePromise = result.current.deleteAlist(0, target);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(2);
    expect(onSaveConfig.mock.calls[1][0].alist_targets).toEqual([]);
  });

  it('guards testAlist against double submission and tracks testingAlist busy state safely on unmount', async () => {
    let resolveTest!: (val: { message: string }) => void;
    const calls = installFetchRouter({
      'POST /api/test/alist': () =>
        new Promise<{ message: string }>((resolve) => {
          resolveTest = resolve;
        }),
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const target = makeAlist();
    const config = makeConfig({ alist_targets: [target] });

    const { result, unmount } = renderHook(() => useAlistTargetsState({ config, onSaveConfig }), {
      wrapper,
    });

    expect(result.current.testingAlist).toBe(false);
    let t1: Promise<void> | undefined;
    let t2: Promise<void> | undefined;
    act(() => {
      t1 = result.current.testAlist(target);
      t2 = result.current.testAlist(target);
    });
    expect(result.current.testingAlist).toBe(true);
    expect(calls.filter((c) => c.url.includes('/api/test/alist'))).toHaveLength(1);

    unmount();
    resolveTest({ message: 'Alist OK' });
    await act(async () => {
      await Promise.all([t1, t2]);
    });
  });

  it('rejects non-HTTP host URLs and aborts pending test when modal closes', async () => {
    let capturedSignal: AbortSignal | undefined;
    let resolveTest!: (val: { message: string }) => void;
    const testSpy = vi.spyOn(integrationsApi, 'testAlist').mockImplementation((_target, opts) => {
      capturedSignal = opts?.signal;
      return new Promise<{ message: string }>((resolve) => {
        resolveTest = resolve;
      });
    });

    try {
      const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
      const target = makeAlist();
      const config = makeConfig({ alist_targets: [target] });
      const { result } = renderHook(() => useAlistTargetsState({ config, onSaveConfig }), {
        wrapper,
      });

      act(() => {
        result.current.setEditAl({
          idx: -1,
          item: makeAlist({ host: 'ftp://alist.lan:5244' }),
        });
      });

      let saved = true;
      await act(async () => {
        saved = await result.current.saveAlistItem();
      });
      expect(saved).toBe(false);
      expect(result.current.alFieldErrors.host).toBe('请填写有效的 http:// 或 https:// 地址');
      expect(onSaveConfig).not.toHaveBeenCalled();

      let testPromise: Promise<void> | undefined;
      act(() => {
        testPromise = result.current.testAlist(target);
      });
      expect(result.current.testingAlist).toBe(true);
      expect(result.current.testingAlistId).toBe(target.id);
      expect(capturedSignal?.aborted).toBe(false);

      act(() => {
        result.current.closeAlistModal();
      });
      expect(result.current.editAl).toBeNull();
      expect(capturedSignal?.aborted).toBe(true);

      resolveTest({ message: 'late' });
      await act(async () => {
        await testPromise;
      });
      expect(result.current.testingAlist).toBe(false);
      expect(result.current.testingAlistId).toBeNull();
    } finally {
      testSpy.mockRestore();
    }
  });
});
