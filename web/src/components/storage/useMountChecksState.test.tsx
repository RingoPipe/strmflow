import type { ReactNode } from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { AppConfig, CloudStatusRule } from '../../types/config';
import { getToasts } from '../../stores/toastStore';
import { installFetchRouter, jsonResponse, makeConfig, makeTask } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useMountChecksState } from './useMountChecksState';

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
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

describe('useMountChecksState', () => {
  it('validates rule name and reports save failure and success', async () => {
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('保存掉盘规则失败'))
      .mockResolvedValueOnce(undefined);
    const config = makeConfig({ mount_checks: [] });

    const { result } = renderHook(() => useMountChecksState({ config, tasks: [], onSaveConfig }), {
      wrapper,
    });

    act(() => result.current.openAddMount());
    expect(result.current.editMount?.idx).toBe(-1);

    act(() => {
      result.current.setEditMount({
        idx: -1,
        item: makeMount({ name: '   ' }),
      });
    });

    let saved = true;
    await act(async () => {
      saved = await result.current.saveMountItem();
    });
    expect(saved).toBe(false);
    expect(result.current.mountFieldErrors).toEqual({ name: '请填写配置组名称' });
    expect(onSaveConfig).not.toHaveBeenCalled();

    act(() => {
      result.current.setEditMount({
        idx: -1,
        item: makeMount({ name: 'Primary Mount' }),
      });
    });

    await act(async () => {
      saved = await result.current.saveMountItem();
    });
    expect(saved).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存掉盘规则失败' })
    );

    await act(async () => {
      saved = await result.current.saveMountItem();
    });
    expect(saved).toBe(true);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '掉盘检测规则已保存' })
    );
  });

  it('handles unnamed bound rules, out-of-range indices, probe tests, and delete confirmations', async () => {
    const user = userEvent.setup();
    let failProbe = false;
    installFetchRouter({
      'POST /api/test/mount-check': () =>
        failProbe ? jsonResponse({ error: '探活超时' }, 502) : { message: '探活正常' },
    });

    const unnamedBound = makeMount({ id: 'mnt-unnamed', name: '', enabled: true });
    const unnamedUnbound = makeMount({ id: 'mnt-free', name: '', enabled: true });
    const config = makeConfig({ mount_checks: [unnamedBound, unnamedUnbound] });
    const tasks = [makeTask({ id: 't-1', name: '4K 同步', mount_check_group_id: 'mnt-unnamed' })];
    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});

    const { result } = renderHook(() => useMountChecksState({ config, tasks, onSaveConfig }), {
      wrapper,
    });

    // Edit creates a deep clone
    act(() => result.current.openEditMount(0, unnamedBound));
    expect(result.current.editMount?.item).not.toBe(unnamedBound);

    // Probe test success and error
    await act(async () => {
      await result.current.testMount(unnamedBound);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '探活正常' })
    );

    failProbe = true;
    await act(async () => {
      await result.current.testMount(unnamedBound);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '探活超时' })
    );

    // Disabling an unnamed bound rule omits quoted label in confirmation copy
    let pending: Promise<void> | undefined;
    act(() => {
      pending = result.current.toggleMount(0, false);
    });
    expect(
      await screen.findByText(/掉盘检测当前正被以下同步任务绑定：4K 同步/)
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await pending;
    });
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Deleting an unnamed bound rule is blocked with clean message
    await act(async () => {
      await result.current.deleteMount(0);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: expect.stringContaining('无法删除掉盘检测，当前仍被以下同步任务绑定：4K 同步'),
      })
    );

    // Out-of-range index on toggleMount and deleteMount does not crash
    await act(async () => {
      await result.current.toggleMount(99, false);
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);

    act(() => {
      pending = result.current.deleteMount(99);
    });
    expect(await screen.findByText('删除掉盘检测？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await act(async () => {
      await pending;
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(2);
  });

  it('rejects invalid sign_file_url and guards concurrent mount probes with testingMountId', async () => {
    let resolveProbe!: (val: { message: string }) => void;
    const calls = installFetchRouter({
      'POST /api/test/mount-check': () =>
        new Promise<{ message: string }>((resolve) => {
          resolveProbe = resolve;
        }),
    });

    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const rule = makeMount();
    const config = makeConfig({ mount_checks: [rule] });
    const { result } = renderHook(() => useMountChecksState({ config, tasks: [], onSaveConfig }), {
      wrapper,
    });

    act(() => {
      result.current.setEditMount({
        idx: -1,
        item: makeMount({ sign_file_url: 'javascript:alert(1)' }),
      });
    });

    let saved = true;
    await act(async () => {
      saved = await result.current.saveMountItem();
    });
    expect(saved).toBe(false);
    expect(result.current.mountFieldErrors.sign_file_url).toBe(
      '请填写有效的 http:// 或 https:// 地址'
    );
    expect(onSaveConfig).not.toHaveBeenCalled();

    let p1: Promise<void> | undefined;
    let p2: Promise<void> | undefined;
    act(() => {
      p1 = result.current.testMount(rule);
      p2 = result.current.testMount(rule);
    });
    expect(result.current.testingMountId).toBe(rule.id);
    expect(calls.filter((c) => c.url.includes('/api/test/mount-check'))).toHaveLength(1);

    resolveProbe({ message: '探活正常' });
    await act(async () => {
      await Promise.all([p1, p2]);
    });
    expect(result.current.testingMountId).toBeNull();
  });
});
