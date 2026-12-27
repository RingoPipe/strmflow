import { describe, expect, it, vi } from 'vitest';
import type { DisplayLogEvent } from '../../../stores/sseLogStore';
import { getToasts } from '../../../stores/toastStore';
import { installFetchRouter, jsonResponse } from '../../../test/fixtures';
import { clearLiveLogsBuffer, copyVisibleLogs, exportVisibleLogs } from './liveLogsActions';

const SAMPLE_LOGS: DisplayLogEvent[] = [
  {
    id: 1,
    timestamp: '2026-01-02T10:00:00Z',
    level: 'INFO',
    scope: 'sync',
    message: 'done',
    formattedTime: '10:00:00',
  },
];

describe('liveLogsActions', () => {
  it('notifies info when copying or exporting an empty log list', async () => {
    await copyVisibleLogs([]);
    exportVisibleLogs([]);

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '当前无可复制的日志' })
    );
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '当前无可导出的日志' })
    );
  });

  it('exports visible logs as a downloadable text file', () => {
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const createObjectURL = vi.fn(() => 'blob:mock-log');
    const revokeObjectURL = vi.fn();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      writable: true,
      value: createObjectURL,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      configurable: true,
      writable: true,
      value: revokeObjectURL,
    });

    try {
      exportVisibleLogs(SAMPLE_LOGS);
      expect(createObjectURL).toHaveBeenCalledTimes(1);
      expect(clickSpy).toHaveBeenCalledTimes(1);
      expect(revokeObjectURL).toHaveBeenCalledWith('blob:mock-log');
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已导出 1 条日志' })
      );
    } finally {
      clickSpy.mockRestore();
      Object.defineProperty(URL, 'createObjectURL', {
        configurable: true,
        writable: true,
        value: origCreateObjectURL,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        configurable: true,
        writable: true,
        value: origRevokeObjectURL,
      });
    }
  });

  it('aborts clearLiveLogsBuffer when confirmation is cancelled and reports API failures', async () => {
    const onBufferCleared = vi.fn();
    const cancelConfirm = vi.fn().mockResolvedValue(false);
    await clearLiveLogsBuffer(cancelConfirm, onBufferCleared);
    expect(onBufferCleared).not.toHaveBeenCalled();

    installFetchRouter({
      'POST /api/logs/clear-mem': () => jsonResponse({ error: 'backend unavailable' }, 500),
    });
    const acceptConfirm = vi.fn().mockResolvedValue(true);
    await clearLiveLogsBuffer(acceptConfirm, onBufferCleared);

    expect(onBufferCleared).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'backend unavailable' })
    );
  });

  it('cleans up anchor element and revokes object URL even when link.click throws', () => {
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const createObjectURL = vi.fn(() => 'blob:mock-throw');
    const revokeObjectURL = vi.fn();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {
      throw new Error('download blocked');
    });

    Object.defineProperty(URL, 'createObjectURL', {
      configurable: true,
      writable: true,
      value: createObjectURL,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      configurable: true,
      writable: true,
      value: revokeObjectURL,
    });

    try {
      const anchorsBefore = document.body.querySelectorAll('a').length;
      exportVisibleLogs(SAMPLE_LOGS);
      expect(revokeObjectURL).toHaveBeenCalledWith('blob:mock-throw');
      expect(document.body.querySelectorAll('a').length).toBe(anchorsBefore);
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'download blocked' })
      );
    } finally {
      clickSpy.mockRestore();
      Object.defineProperty(URL, 'createObjectURL', {
        configurable: true,
        writable: true,
        value: origCreateObjectURL,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        configurable: true,
        writable: true,
        value: origRevokeObjectURL,
      });
    }
  });

  it('skips API call, state reset, and toasts when unmounted during clearLiveLogsBuffer', async () => {
    const calls = installFetchRouter({
      'POST /api/logs/clear-mem': () => ({ ok: true }),
    });
    const onBufferCleared = vi.fn();
    let mounted = true;

    const confirmAfterUnmount = vi.fn().mockImplementation(async () => {
      mounted = false;
      return true;
    });
    const toastsBefore = getToasts().length;
    await clearLiveLogsBuffer(confirmAfterUnmount, onBufferCleared, {
      isMounted: () => mounted,
    });

    expect(calls.filter((c) => c.url === '/api/logs/clear-mem')).toHaveLength(0);
    expect(onBufferCleared).not.toHaveBeenCalled();
    expect(getToasts()).toHaveLength(toastsBefore);

    let resolveApi!: (val: { ok: boolean }) => void;
    installFetchRouter({
      'POST /api/logs/clear-mem': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveApi = resolve;
        }),
    });
    mounted = true;
    const clearPromise = clearLiveLogsBuffer(vi.fn().mockResolvedValue(true), onBufferCleared, {
      isMounted: () => mounted,
    });
    await Promise.resolve();
    mounted = false;
    resolveApi({ ok: true });
    await clearPromise;

    expect(onBufferCleared).not.toHaveBeenCalled();
    expect(getToasts()).toHaveLength(toastsBefore);
  });

  it('skips toast notifications when unmounted before or during copyVisibleLogs', async () => {
    const toastsBefore = getToasts().length;
    await copyVisibleLogs([], { isMounted: () => false });
    expect(getToasts()).toHaveLength(toastsBefore);

    let resolveWrite!: () => void;
    const origClipboard = navigator.clipboard;
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: {
        writeText: vi.fn(
          () =>
            new Promise<void>((resolve) => {
              resolveWrite = resolve;
            })
        ),
      },
    });

    try {
      let mounted = true;
      const copyPromise = copyVisibleLogs(SAMPLE_LOGS, { isMounted: () => mounted });
      mounted = false;
      resolveWrite();
      await copyPromise;
      expect(getToasts()).toHaveLength(toastsBefore);
    } finally {
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: origClipboard,
      });
    }
  });
});
