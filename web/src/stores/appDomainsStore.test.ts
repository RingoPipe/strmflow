import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  registerJobPollTrigger,
  resetAppDomainsStore,
  setAppConfig,
  setAppDomainsStateForTest,
  triggerJobPoll,
  useAccountsDomain,
  useAppConfig,
  useAppDomainCounts,
  useApprovals,
  useBootstrapState,
  useDrives,
  useTasks,
} from './appDomainsStore';
import { makeConfig, makeDrive, makeTask } from '../test/fixtures';

describe('appDomainsStore', () => {
  it('exposes granular referentially stable snapshots and resets cleanly', () => {
    const config = makeConfig();
    const drive = makeDrive();
    const task = makeTask();

    const { result: configHook } = renderHook(() => useAppConfig());
    const { result: drivesHook } = renderHook(() => useDrives());
    const { result: tasksHook } = renderHook(() => useTasks());
    const { result: accountsHook } = renderHook(() => useAccountsDomain());
    const { result: approvalsHook } = renderHook(() => useApprovals());
    const { result: countsHook } = renderHook(() => useAppDomainCounts());
    const { result: bootstrapHook } = renderHook(() => useBootstrapState());

    expect(configHook.current).toBeNull();
    expect(drivesHook.current).toEqual([]);
    expect(tasksHook.current).toEqual([]);
    expect(accountsHook.current.accounts).toEqual([]);
    expect(approvalsHook.current).toEqual([]);
    expect(countsHook.current).toEqual({
      accountCount: 0,
      driveCount: 0,
      taskCount: 0,
      approvalCount: 0,
    });

    const initialAccountsSnapshot = accountsHook.current;

    act(() => {
      setAppDomainsStateForTest({
        config,
        drives: [drive],
        tasks: [task],
      });
    });

    expect(configHook.current).toBe(config);
    expect(drivesHook.current).toEqual([drive]);
    expect(tasksHook.current).toEqual([task]);
    expect(accountsHook.current).toBe(initialAccountsSnapshot);
    expect(countsHook.current).toEqual({
      accountCount: 0,
      driveCount: 1,
      taskCount: 1,
      approvalCount: 0,
    });
    expect(bootstrapHook.current.config).toBe(config);

    act(() => {
      setAppConfig((prev) =>
        prev ? { ...prev, server: { ...prev.server, debounce_seconds: 9 } } : null
      );
    });
    expect(configHook.current?.server.debounce_seconds).toBe(9);

    act(() => {
      resetAppDomainsStore();
    });

    expect(configHook.current).toBeNull();
    expect(drivesHook.current).toEqual([]);
    expect(tasksHook.current).toEqual([]);
    expect(countsHook.current.driveCount).toBe(0);
  });

  it('registers, invokes, and unregisters the module-level job poll trigger', () => {
    const handler = vi.fn();
    const unregister = registerJobPollTrigger(handler);

    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(1);

    // Session reset must preserve the mounted shell's trigger registration
    resetAppDomainsStore();
    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(2);

    unregister();
    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(2);
  });
});
