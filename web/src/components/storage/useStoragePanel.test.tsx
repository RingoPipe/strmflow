import type { ReactNode } from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { AlistTarget, AppConfig, CloudStatusRule, RcloneTarget } from '../../types/config';
import { ApiError } from '../../api/client';
import { installFetchRouter, jsonResponse, makeConfig, makeTask } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { useStoragePanel } from './useStoragePanel';

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeRclone(overrides: Partial<RcloneTarget> = {}): RcloneTarget {
  return {
    id: 'rc-1',
    name: 'Primary Rclone',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: '/vfs/refresh',
    username: 'admin',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [{ from_prefix: '/gd', to_prefix: '/mnt/gd' }],
    regex_mappings: [],
    ...overrides,
  };
}

function makeAlist(overrides: Partial<AlistTarget> = {}): AlistTarget {
  return {
    id: 'al-1',
    name: 'Primary Alist',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: '',
    timeout_seconds: 60,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

function makeMount(overrides: Partial<CloudStatusRule> = {}): CloudStatusRule {
  return {
    id: 'mnt-1',
    name: 'GD Mount',
    enabled: true,
    sign_file: '/mnt/gd/.ok',
    sign_file_url: 'http://127.0.0.1:5244/api/public/settings',
    ...overrides,
  };
}

describe('useStoragePanel', () => {
  it('switches tabs and manages Rclone add/edit/save/toggle/test/delete flows', async () => {
    const user = userEvent.setup();
    let shouldFailTest = false;
    installFetchRouter({
      'POST /api/test/rclone': () =>
        shouldFailTest
          ? jsonResponse({ error: 'Rclone 连接被拒绝' }, 502)
          : { message: 'Rclone 正常' },
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const initialRclone = makeRclone();
    const config = makeConfig({ rclone_targets: [initialRclone] });

    const { result } = renderHook(() => useStoragePanel({ config, onSaveConfig }), {
      wrapper,
    });

    expect(result.current.tab).toBe('rclone');
    act(() => result.current.setTab('alist'));
    expect(result.current.tab).toBe('alist');

    // Open add modal and save
    act(() => result.current.openAddRclone());
    expect(result.current.editRc?.idx).toBe(-1);

    await act(async () => {
      await result.current.saveRcloneItem();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(onSaveConfig.mock.calls[0][0].rclone_targets).toHaveLength(2);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Rclone 实例已保存' })
    );

    // Open edit modal creates a deep clone
    act(() => result.current.openEditRclone(0, initialRclone));
    expect(result.current.editRc?.idx).toBe(0);
    expect(result.current.editRc?.item).not.toBe(initialRclone);

    // Toggle enabled
    await act(async () => {
      await result.current.toggleRclone(0, false);
    });
    expect(onSaveConfig.mock.calls[1][0].rclone_targets[0].enabled).toBe(false);

    // Test connection success & failure
    await act(async () => {
      await result.current.testRclone(initialRclone);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Rclone 正常' })
    );

    shouldFailTest = true;
    await act(async () => {
      await result.current.testRclone(initialRclone);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Rclone 连接被拒绝' })
    );

    // Delete Rclone: cancel first
    let deletePromise: Promise<void>;
    act(() => {
      deletePromise = result.current.deleteRclone(0, initialRclone);
    });
    expect(await screen.findByText('删除 Rclone「Primary Rclone」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await deletePromise!;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(2);

    // Delete Rclone: confirm
    act(() => {
      deletePromise = result.current.deleteRclone(0, initialRclone);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise!;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(3);
    expect(onSaveConfig.mock.calls[2][0].rclone_targets).toEqual([]);
  });

  it('manages Alist and MountCheck CRUD, probe testing, and confirmed Alist delete', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/test/alist': () => ({ message: 'Alist 连接成功' }),
      'POST /api/test/mount-check': () => jsonResponse({ error: '标志文件不存在' }, 500),
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const alist = makeAlist();
    const mount = makeMount();
    const config = makeConfig({ alist_targets: [alist], mount_checks: [mount] });

    const { result } = renderHook(() => useStoragePanel({ config, onSaveConfig }), {
      wrapper,
    });

    // Alist add/edit/toggle/test/delete
    act(() => result.current.openAddAlist());
    expect(result.current.editAl?.idx).toBe(-1);
    act(() => result.current.openEditAlist(0, alist));
    expect(result.current.editAl?.item).not.toBe(alist);

    await act(async () => {
      await result.current.saveAlistItem();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Alist 实例已保存' })
    );

    await act(async () => {
      await result.current.toggleAlist(0, false);
      await result.current.testAlist(alist);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Alist 连接成功' })
    );

    let deleteAlistPromise: Promise<void>;
    act(() => {
      deleteAlistPromise = result.current.deleteAlist(0, alist);
    });
    expect(await screen.findByText('删除 Alist「Primary Alist」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deleteAlistPromise!;
    });
    expect(onSaveConfig.mock.calls[onSaveConfig.mock.calls.length - 1][0].alist_targets).toEqual(
      []
    );

    // Mount check add/edit/toggle/test/delete
    act(() => result.current.openAddMount());
    expect(result.current.editMount?.idx).toBe(-1);
    act(() => result.current.openEditMount(0, mount));
    expect(result.current.editMount?.item).not.toBe(mount);

    await act(async () => {
      await result.current.saveMountItem();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '掉盘检测规则已保存' })
    );

    await act(async () => {
      await result.current.toggleMount(0, false);
      await result.current.testMount(mount);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '标志文件不存在' })
    );

    // Mount check delete: cancel first -> no save call
    const saveCallsBeforeDelete = onSaveConfig.mock.calls.length;
    let deleteMountPromise: Promise<void>;
    act(() => {
      deleteMountPromise = result.current.deleteMount(0);
    });
    expect(await screen.findByText('删除掉盘检测「GD Mount」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await deleteMountPromise!;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(saveCallsBeforeDelete);

    // Mount check delete: confirm
    act(() => {
      deleteMountPromise = result.current.deleteMount(0);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deleteMountPromise!;
    });
    expect(onSaveConfig.mock.calls[onSaveConfig.mock.calls.length - 1][0].mount_checks).toEqual([]);
  });

  it('tracks shared regex draft dirty state, resets changes, and handles save success and failure', async () => {
    let failSave = false;
    const onSaveConfig = vi.fn(async () => {
      if (failSave) throw new Error('保存正则失败');
    });
    const config = makeConfig({
      rclone_shared_mappings: [{ regex: '^/a/(.*)$', replacement: '/b/$1' }],
    });

    const { result } = renderHook(() => useStoragePanel({ config, onSaveConfig }), {
      wrapper,
    });

    expect(result.current.isDirty).toBe(false);

    act(() => {
      result.current.setSharedRegex([{ regex: '^/x/(.*)$', replacement: '/y/$1' }]);
    });
    expect(result.current.isDirty).toBe(true);

    // Reset restores original rules
    act(() => result.current.reset());
    expect(result.current.isDirty).toBe(false);
    expect(result.current.sharedRegex).toEqual([{ regex: '^/a/(.*)$', replacement: '/b/$1' }]);

    // Save error notifies and resets saving flag
    act(() => {
      result.current.setSharedRegex([{ regex: '^/x/(.*)$', replacement: '/y/$1' }]);
    });
    failSave = true;
    await act(async () => {
      await result.current.saveSharedRegex();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存正则失败' })
    );
    expect(result.current.saving).toBe(false);

    // Save success notifies
    failSave = false;
    await act(async () => {
      await result.current.saveSharedRegex();
    });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '共享正则已保存' })
      );
    });
    expect(result.current.saving).toBe(false);
  });

  it('catches non-401 errors across all toggle/delete mutations and suppresses 401 toasts', async () => {
    const user = userEvent.setup();
    const rclone = makeRclone();
    const alist = makeAlist();
    const mount = makeMount();
    const config = makeConfig({
      rclone_targets: [rclone],
      alist_targets: [alist],
      mount_checks: [mount],
    });
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('rclone toggle failed'))
      .mockRejectedValueOnce(new Error('rclone delete failed'))
      .mockRejectedValueOnce(new Error('alist toggle failed'))
      .mockRejectedValueOnce(new Error('alist delete failed'))
      .mockRejectedValueOnce(new Error('mount toggle failed'))
      .mockRejectedValueOnce(new Error('mount delete failed'))
      .mockRejectedValueOnce(new ApiError('UNAUTHORIZED', 401));

    const { result } = renderHook(() => useStoragePanel({ config, onSaveConfig }), {
      wrapper,
    });

    await act(async () => {
      await result.current.toggleRclone(0, false);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'rclone toggle failed' })
    );

    let pending: Promise<void>;
    act(() => {
      pending = result.current.deleteRclone(0, rclone);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await pending!;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'rclone delete failed' })
    );

    await act(async () => {
      await result.current.toggleAlist(0, false);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'alist toggle failed' })
    );

    act(() => {
      pending = result.current.deleteAlist(0, alist);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await pending!;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'alist delete failed' })
    );

    await act(async () => {
      await result.current.toggleMount(0, false);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'mount toggle failed' })
    );

    act(() => {
      pending = result.current.deleteMount(0);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await pending!;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'mount delete failed' })
    );

    // 401 error is suppressed without flashing a toast
    resetToastStore();
    await act(async () => {
      await result.current.toggleRclone(0, false);
    });
    expect(getToasts()).toHaveLength(0);
  });

  it('blocks deleting bound mount-check rules and requires confirmation when disabling bound rules', async () => {
    const user = userEvent.setup();
    const boundRule = makeMount({ id: 'mnt-bound', name: 'GD 主挂载', enabled: true });
    const disabledBoundRule = makeMount({
      id: 'mnt-disabled-bound',
      name: '备用挂载',
      enabled: false,
    });
    const unboundRule = makeMount({ id: 'mnt-free', name: '未绑定挂载', enabled: true });
    const config = makeConfig({ mount_checks: [boundRule, disabledBoundRule, unboundRule] });
    const tasks = [
      makeTask({ id: 't-1', name: '电影同步', mount_check_group_id: 'mnt-bound' }),
      makeTask({ id: 't-2', name: '剧集同步', mount_check_group_id: 'mnt-bound' }),
      makeTask({ id: 't-3', name: '动漫同步', mount_check_group_id: 'mnt-disabled-bound' }),
    ];
    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});

    const { result } = renderHook(() => useStoragePanel({ config, tasks, onSaveConfig }), {
      wrapper,
    });

    // Deleting a bound rule is blocked with bound task names and never calls onSaveConfig.
    await act(async () => {
      await result.current.deleteMount(0);
    });
    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: expect.stringContaining('电影同步、剧集同步'),
      })
    );

    // Disabling a bound rule prompts confirmation with affected task names; cancel aborts save.
    let togglePromise: Promise<void>;
    act(() => {
      togglePromise = result.current.toggleMount(0, false);
    });
    expect(await screen.findByText(/电影同步、剧集同步/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await togglePromise!;
    });
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Confirming disable saves the updated mount_checks list.
    act(() => {
      togglePromise = result.current.toggleMount(0, false);
    });
    await user.click(await screen.findByRole('button', { name: '确认禁用' }));
    await act(async () => {
      await togglePromise!;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(onSaveConfig.mock.calls[0][0].mount_checks[0].enabled).toBe(false);

    // Enabling a bound rule saves directly without confirmation.
    await act(async () => {
      await result.current.toggleMount(1, true);
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(2);
    expect(onSaveConfig.mock.calls[1][0].mount_checks[1].enabled).toBe(true);

    // Disabling an unbound rule saves directly without confirmation.
    await act(async () => {
      await result.current.toggleMount(2, false);
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(3);
    expect(onSaveConfig.mock.calls[2][0].mount_checks[2].enabled).toBe(false);
  });

  it('defaults sharedRegex to an empty array when rclone_shared_mappings is missing at runtime', () => {
    const config = makeConfig({
      rclone_shared_mappings: undefined as unknown as AppConfig['rclone_shared_mappings'],
    });
    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});

    const { result } = renderHook(() => useStoragePanel({ config, onSaveConfig }), {
      wrapper,
    });

    expect(result.current.sharedRegex).toEqual([]);
    expect(result.current.isDirty).toBe(false);
  });
});
