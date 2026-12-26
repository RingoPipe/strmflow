import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { makeAccount, makePool } from '../../test/fixtures';
import { usePoolEditor } from './usePoolEditor';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usePoolEditor', () => {
  it('tracks dirty state, clears name validation error on name edit, and resets errors when switching pools', async () => {
    const acc1 = makeAccount({ id: 'acc-1', enabled: true });
    const acc2 = makeAccount({ id: 'acc-2', enabled: false });
    const { result } = renderHook(() => usePoolEditor([acc1, acc2]));

    expect(result.current.isEditingPoolDirty).toBe(false);

    // Saving when no pool is open is a no-op
    const saveSpy = vi.spyOn(accountsApi, 'savePool');
    await act(async () => {
      await result.current.handleSavePool();
    });
    expect(saveSpy).not.toHaveBeenCalled();

    // Open new pool draft with enabled accounts only
    act(() => {
      result.current.openNewPool();
    });
    expect(result.current.isEditingPoolDirty).toBe(false);
    expect(result.current.editingPool?.account_ids).toEqual(['acc-1']);

    // Whitespace name sets field error
    await act(async () => {
      await result.current.handleSavePool();
    });
    expect(result.current.poolFieldErrors).toEqual({ name: '请填写号池名称' });

    // Editing a non-name field marks dirty while preserving existing name error
    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        description: '仅修改备注',
      });
    });
    expect(result.current.isEditingPoolDirty).toBe(true);
    expect(result.current.poolFieldErrors).toEqual({ name: '请填写号池名称' });

    // Editing name clears the name error
    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '新号池',
      });
    });
    expect(result.current.poolFieldErrors).toEqual({});

    // Editing name again when no error exists keeps error map empty
    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '新号池 v2',
      });
    });
    expect(result.current.poolFieldErrors).toEqual({});

    // Switching to another pool ID resets baseline and clears dirty state
    act(() => {
      result.current.setEditingPool({
        id: 'pool-existing',
        name: '已有号池',
        description: '',
        account_ids: ['acc-1'],
        strategy: 'round_robin',
        cooldown_base_secs: 20,
      });
    });
    expect(result.current.isEditingPoolDirty).toBe(false);

    // Closing resets editor state
    act(() => {
      result.current.setEditingPool(null);
    });
    expect(result.current.editingPool).toBeNull();
    expect(result.current.isEditingPoolDirty).toBe(false);
  });

  it('prevents closing or double-submitting while savePool is in flight', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const deferred = createDeferred<ReturnType<typeof makePool>>();
    const saveSpy = vi.spyOn(accountsApi, 'savePool').mockReturnValueOnce(deferred.promise);

    const { result } = renderHook(() => usePoolEditor([makeAccount({ id: 'acc-1' })]));

    act(() => {
      result.current.setEditingPool({
        name: '  并发池  ',
        description: '  说明  ',
        account_ids: ['acc-1'],
        strategy: 'least_inflight',
        cooldown_base_secs: 15,
      });
    });

    let pendingSave!: Promise<void>;
    act(() => {
      pendingSave = result.current.handleSavePool();
    });
    expect(result.current.saving).toBe(true);

    // Attempt to close or submit again while saving is ignored
    act(() => {
      result.current.setEditingPool(null);
    });
    expect(result.current.editingPool).not.toBeNull();

    await act(async () => {
      await result.current.handleSavePool();
    });
    expect(saveSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      deferred.resolve(makePool({ id: 'pool-1', name: '并发池' }));
      await pendingSave;
    });

    expect(result.current.saving).toBe(false);
    expect(result.current.editingPool).toBeNull();
    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '号池「并发池」已保存' })
    );
  });

  it('toggles members and surfaces fallback error toast when savePool rejects with non-Error', async () => {
    vi.spyOn(accountsApi, 'savePool').mockRejectedValueOnce(null);

    const { result } = renderHook(() =>
      usePoolEditor([makeAccount({ id: 'acc-1' }), makeAccount({ id: 'acc-2' })])
    );

    act(() => {
      result.current.toggleMember('acc-1');
    });
    expect(result.current.editingPool).toBeNull();

    act(() => {
      result.current.openNewPool();
    });
    act(() => {
      result.current.toggleMember('acc-2');
    });
    expect(result.current.editingPool?.account_ids).toEqual(['acc-1']);

    act(() => {
      result.current.toggleMember('acc-2');
    });
    expect(result.current.editingPool?.account_ids).toEqual(['acc-1', 'acc-2']);

    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '失败池',
      });
    });

    await act(async () => {
      await result.current.handleSavePool();
    });

    expect(result.current.saving).toBe(false);
    expect(result.current.editingPool).not.toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存号池失败' })
    );
  });

  it('normalizes out-of-range cooldown_base_secs, handles same-tick toggles, and skips state updates after unmount', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const deferred = createDeferred<ReturnType<typeof makePool>>();
    const saveSpy = vi.spyOn(accountsApi, 'savePool').mockReturnValueOnce(deferred.promise);

    const { result, unmount } = renderHook(() =>
      usePoolEditor([makeAccount({ id: 'acc-1' }), makeAccount({ id: 'acc-2' })])
    );

    act(() => {
      result.current.openNewPool();
    });

    // Rapid same-tick toggles should both apply via editingPoolRef
    act(() => {
      result.current.toggleMember('acc-1');
      result.current.toggleMember('acc-2');
    });
    expect(result.current.editingPool?.account_ids).toEqual([]);

    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '边界号池',
        cooldown_base_secs: Number.NaN,
      });
    });

    let pendingSave!: Promise<void>;
    act(() => {
      pendingSave = result.current.handleSavePool();
    });

    // Mutating draft or toggling members while saving is ignored
    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '不应覆盖',
      });
      result.current.toggleMember('acc-1');
    });
    expect(result.current.editingPool?.name).toBe('边界号池');
    expect(result.current.editingPool?.account_ids).toEqual([]);

    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        name: '边界号池',
        cooldown_base_secs: 15,
      })
    );

    unmount();
    await act(async () => {
      deferred.resolve(makePool({ id: 'pool-boundary', name: '边界号池' }));
      await pendingSave;
    });
    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });
});
