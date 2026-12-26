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
});
