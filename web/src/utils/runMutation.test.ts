import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/client';
import { runMutation } from './runMutation';

describe('runMutation', () => {
  it('returns the resolved value without calling notify on success', async () => {
    const notify = vi.fn();
    const result = await runMutation(async () => 'saved', notify);

    expect(result).toBe('saved');
    expect(notify).not.toHaveBeenCalled();
  });

  it('reports non-abort, non-401 errors via notify and supports fallbackMessage', async () => {
    const notify = vi.fn();

    const r1 = await runMutation(async () => {
      throw new ApiError('保存失败：磁盘已满', 500);
    }, notify);
    expect(r1).toBeUndefined();
    expect(notify).toHaveBeenCalledWith('error', '保存失败：磁盘已满');

    const r2 = await runMutation(
      async () => {
        throw new Error('');
      },
      notify,
      { fallbackMessage: '操作失败' }
    );
    expect(r2).toBeUndefined();
    expect(notify).toHaveBeenCalledWith('error', '操作失败');
  });

  it('suppresses error toasts for AbortError and HTTP 401 unauthorized errors', async () => {
    const notify = vi.fn();

    await runMutation(async () => {
      throw new DOMException('Aborted', 'AbortError');
    }, notify);
    await runMutation(async () => {
      throw { name: 'AbortError' };
    }, notify);
    await runMutation(async () => {
      throw new ApiError('UNAUTHORIZED', 401);
    }, notify);
    await runMutation(async () => {
      throw new Error('UNAUTHORIZED');
    }, notify);

    expect(notify).not.toHaveBeenCalled();
  });

  it('catches synchronous throws and absorbs notify sink errors without unhandled rejections', async () => {
    const throwingNotify = vi.fn().mockImplementation(() => {
      throw new Error('toast container unmounted');
    });

    const syncResult = await runMutation(() => {
      throw new Error('sync boom');
    }, throwingNotify);

    expect(syncResult).toBeUndefined();
    expect(throwingNotify).toHaveBeenCalledWith('error', 'sync boom');
  });

  it('handles concurrent mutations independently', async () => {
    const notify = vi.fn();
    const [okRes, errRes] = await Promise.all([
      runMutation(async () => 42, notify),
      runMutation(async () => {
        throw new Error('second failed');
      }, notify),
    ]);

    expect(okRes).toBe(42);
    expect(errRes).toBeUndefined();
    expect(notify).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledWith('error', 'second failed');
  });
});
