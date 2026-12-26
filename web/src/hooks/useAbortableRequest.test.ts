import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { useAbortableRequest } from './useAbortableRequest';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeAbortError(): Error {
  const err = new Error('The operation was aborted.');
  err.name = 'AbortError';
  return err;
}

describe('useAbortableRequest', () => {
  it('manages loading state and invokes onSuccess and onFinally on normal completion', async () => {
    const deferred = createDeferred<string>();
    const onSuccess = vi.fn();
    const onError = vi.fn();
    const onFinally = vi.fn();

    const { result } = renderHook(() => useAbortableRequest());
    expect(result.current.loading).toBe(false);

    let runPromise!: Promise<string | undefined>;
    act(() => {
      runPromise = result.current.run(() => deferred.promise, {
        onSuccess,
        onError,
        onFinally,
      });
    });

    expect(result.current.loading).toBe(true);

    await act(async () => {
      deferred.resolve('ok');
      const value = await runPromise;
      expect(value).toBe('ok');
    });

    expect(result.current.loading).toBe(false);
    expect(onSuccess).toHaveBeenCalledWith('ok');
    expect(onError).not.toHaveBeenCalled();
    expect(onFinally).toHaveBeenCalledTimes(1);
  });

  it('supports initialLoading option', () => {
    const { result } = renderHook(() => useAbortableRequest({ initialLoading: true }));
    expect(result.current.loading).toBe(true);

    act(() => {
      result.current.cancel();
    });
    expect(result.current.loading).toBe(false);
  });

  it('cancels previous request on re-entry and guards against out-of-order responses', async () => {
    const first = createDeferred<string>();
    const second = createDeferred<string>();
    const signals: AbortSignal[] = [];
    const onSuccess1 = vi.fn();
    const onSuccess2 = vi.fn();
    const onFinally1 = vi.fn();
    const onFinally2 = vi.fn();

    const { result } = renderHook(() => useAbortableRequest());

    let p1!: Promise<string | undefined>;
    let p2!: Promise<string | undefined>;

    act(() => {
      p1 = result.current.run(
        (signal) => {
          signals.push(signal);
          return first.promise;
        },
        { onSuccess: onSuccess1, onFinally: onFinally1 }
      );
    });

    expect(signals[0].aborted).toBe(false);

    act(() => {
      p2 = result.current.run(
        (signal) => {
          signals.push(signal);
          return second.promise;
        },
        { onSuccess: onSuccess2, onFinally: onFinally2 }
      );
    });

    expect(signals[0].aborted).toBe(true);
    expect(signals[1].aborted).toBe(false);
    expect(result.current.loading).toBe(true);

    // Second request resolves first
    await act(async () => {
      second.resolve('second-data');
      expect(await p2).toBe('second-data');
    });

    expect(onSuccess2).toHaveBeenCalledWith('second-data');
    expect(onFinally2).toHaveBeenCalledTimes(1);
    expect(result.current.loading).toBe(false);

    // First request resolves late even without honoring AbortSignal
    await act(async () => {
      first.resolve('stale-data');
      expect(await p1).toBeUndefined();
    });

    expect(onSuccess1).not.toHaveBeenCalled();
    expect(onFinally1).not.toHaveBeenCalled();
    expect(result.current.loading).toBe(false);
  });

  it('aborts in-flight request and ignores late results or errors on manual cancel()', async () => {
    const deferred = createDeferred<string>();
    let capturedSignal!: AbortSignal;
    const onSuccess = vi.fn();
    const onError = vi.fn();
    const onFinally = vi.fn();

    const { result } = renderHook(() => useAbortableRequest());

    let runPromise!: Promise<string | undefined>;
    act(() => {
      runPromise = result.current.run(
        (signal) => {
          capturedSignal = signal;
          return deferred.promise;
        },
        { onSuccess, onError, onFinally }
      );
    });

    expect(result.current.loading).toBe(true);
    expect(capturedSignal.aborted).toBe(false);

    act(() => {
      result.current.cancel();
    });

    expect(capturedSignal.aborted).toBe(true);
    expect(result.current.loading).toBe(false);

    await act(async () => {
      deferred.reject(new Error('late network failure'));
      expect(await runPromise).toBeUndefined();
    });

    expect(onSuccess).not.toHaveBeenCalled();
    expect(onError).not.toHaveBeenCalled();
    expect(onFinally).not.toHaveBeenCalled();
  });

  it('aborts in-flight request and skips callbacks on unmount', async () => {
    const deferred = createDeferred<string>();
    let capturedSignal!: AbortSignal;
    const onSuccess = vi.fn();
    const onError = vi.fn();
    const onFinally = vi.fn();

    const { result, unmount } = renderHook(() => useAbortableRequest());

    let runPromise!: Promise<string | undefined>;
    act(() => {
      runPromise = result.current.run(
        (signal) => {
          capturedSignal = signal;
          return deferred.promise;
        },
        { onSuccess, onError, onFinally }
      );
    });

    expect(capturedSignal.aborted).toBe(false);
    unmount();
    expect(capturedSignal.aborted).toBe(true);

    await act(async () => {
      deferred.resolve('after-unmount');
      expect(await runPromise).toBeUndefined();
    });

    expect(onSuccess).not.toHaveBeenCalled();
    expect(onError).not.toHaveBeenCalled();
    expect(onFinally).not.toHaveBeenCalled();
  });

  it('suppresses AbortError silently while forwarding non-abort errors to onError', async () => {
    const onError = vi.fn();
    const { result } = renderHook(() => useAbortableRequest());

    await act(async () => {
      await result.current.run(() => Promise.reject(makeAbortError()), { onError });
    });

    expect(onError).not.toHaveBeenCalled();
    expect(result.current.loading).toBe(false);

    const realError = new Error('server 500');
    await act(async () => {
      await result.current.run(() => Promise.reject(realError), { onError });
    });

    expect(onError).toHaveBeenCalledWith(realError);
    expect(result.current.loading).toBe(false);
  });

  it('ignores non-abort errors from a superseded request while a newer retry is in flight', async () => {
    const first = createDeferred<string>();
    const second = createDeferred<string>();
    const onError1 = vi.fn();
    const onSuccess2 = vi.fn();
    const onFinally1 = vi.fn();
    const onFinally2 = vi.fn();

    const { result } = renderHook(() => useAbortableRequest());

    let p1!: Promise<string | undefined>;
    let p2!: Promise<string | undefined>;

    act(() => {
      p1 = result.current.run(() => first.promise, {
        onError: onError1,
        onFinally: onFinally1,
      });
      p2 = result.current.run(() => second.promise, {
        onSuccess: onSuccess2,
        onFinally: onFinally2,
      });
    });

    await act(async () => {
      first.reject(new Error('stale 500'));
      expect(await p1).toBeUndefined();
    });

    expect(onError1).not.toHaveBeenCalled();
    expect(onFinally1).not.toHaveBeenCalled();
    expect(result.current.loading).toBe(true);

    await act(async () => {
      second.resolve('recovered');
      expect(await p2).toBe('recovered');
    });

    expect(onSuccess2).toHaveBeenCalledWith('recovered');
    expect(onFinally2).toHaveBeenCalledTimes(1);
    expect(result.current.loading).toBe(false);
  });

  it('ignores run() invocations after unmount without starting requestFn', async () => {
    const requestFn = vi.fn(async () => 'never');
    const onSuccess = vi.fn();
    const { result, unmount } = renderHook(() => useAbortableRequest());

    unmount();

    const value = await result.current.run(requestFn, { onSuccess });
    expect(value).toBeUndefined();
    expect(requestFn).not.toHaveBeenCalled();
    expect(onSuccess).not.toHaveBeenCalled();
  });
});
