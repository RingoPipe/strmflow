import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../test/fixtures';
import { fetchMock } from '../test/setup';
import { authApi } from './auth';
import {
  ApiError,
  isAbortError,
  isTimeoutError,
  isUnauthorizedError,
  pickRequestOptions,
  purgeLegacyStoredToken,
  reloadForServerBuild,
  req,
  resetServerBuildTrackerForTest,
  subscribeServerBuildChange,
  subscribeUnauthorized,
} from './client';

describe('api/client helpers', () => {
  afterEach(() => {
    resetServerBuildTrackerForTest();
    window.sessionStorage.clear();
    vi.restoreAllMocks();
  });

  it('identifies AbortError instances and plain objects', () => {
    expect(isAbortError(new DOMException('Aborted', 'AbortError'))).toBe(true);
    expect(isAbortError({ name: 'AbortError' })).toBe(true);
    expect(isAbortError(new Error('Network error'))).toBe(false);
    expect(isAbortError(null)).toBe(false);
    expect(isAbortError('AbortError')).toBe(false);
  });

  it('swallows storage errors in purgeLegacyStoredToken', () => {
    vi.spyOn(window.localStorage, 'removeItem').mockImplementation(() => {
      throw new Error('QuotaExceededError');
    });
    expect(() => purgeLegacyStoredToken()).not.toThrow();
  });

  it('extracts trimmed error or message fields from JSON error responses and preserves body', async () => {
    fetchMock.mockResolvedValueOnce(
      jsonResponse({ error: '  权限不足  ', message: 'ignored fallback' }, 403)
    );
    await expect(req('/api/protected')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(403);
      expect(apiErr.message).toBe('权限不足');
      expect(apiErr.body).toEqual({ error: '  权限不足  ', message: 'ignored fallback' });
      return true;
    });

    fetchMock.mockResolvedValueOnce(
      jsonResponse({ error: '   ', message: '  参数校验失败  ' }, 422)
    );
    await expect(req('/api/validate')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).status).toBe(422);
      expect((err as ApiError).message).toBe('参数校验失败');
      return true;
    });
  });

  it('summarizes and truncates long non-JSON error bodies and handles empty bodies', async () => {
    const longBody = `<div>${'x'.repeat(220)}</div>`;
    fetchMock.mockResolvedValueOnce(
      new Response(longBody, { status: 500, statusText: 'Internal Server Error' })
    );
    await expect(req('/api/fail')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(500);
      expect(apiErr.message).toBe(`HTTP 500 Internal Server Error: ${'x'.repeat(160)}...`);
      expect(apiErr.body).toBe(longBody);
      return true;
    });

    fetchMock.mockResolvedValueOnce(new Response('', { status: 504 }));
    await expect(req('/api/timeout')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).message).toBe('HTTP 504');
      return true;
    });
  });

  it('handles non-JSON 200 response with empty stripped snippet cleanly', async () => {
    fetchMock.mockResolvedValueOnce(new Response('<div>   </div>', { status: 200 }));
    await expect(req('/api/html')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).status).toBe(200);
      expect((err as ApiError).message).toBe('服务器返回了非 JSON 响应 (HTTP 200)');
      return true;
    });
  });

  it('merges custom headers and forwards AbortSignal to fetch', async () => {
    const controller = new AbortController();
    fetchMock.mockResolvedValueOnce(jsonResponse({ ok: true }));

    const result = await req<{ ok: boolean }>('/api/custom', {
      method: 'POST',
      headers: { 'X-Trace-Id': 'trace-123' },
      signal: controller.signal,
    });

    expect(result).toEqual({ ok: true });
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/custom');
    expect(init?.method).toBe('POST');
    expect(init?.signal).toBe(controller.signal);
    expect(init?.headers).toEqual({
      'Content-Type': 'application/json',
      'X-Trace-Id': 'trace-123',
    });
  });

  it('throws ApiError(UNAUTHORIZED, 401) on HTTP 401 responses', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'session expired' }, 401));
    await expect(req('/api/overview')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(401);
      expect(apiErr.message).toBe('UNAUTHORIZED');
      return true;
    });
  });

  it('drains HTTP 401 response bodies before throwing ApiError(UNAUTHORIZED, 401)', async () => {
    const res = jsonResponse({ error: '用户名或密码错误' }, 401);
    const textSpy = vi.spyOn(res, 'text');
    fetchMock.mockResolvedValueOnce(res);

    await expect(
      req('/api/auth/login', { method: 'POST', skipUnauthorizedHandler: true })
    ).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.status).toBe(401);
      expect(apiErr.message).toBe('UNAUTHORIZED');
      return true;
    });

    expect(textSpy).toHaveBeenCalledTimes(1);
    expect(res.bodyUsed).toBe(true);
  });

  it('ignores body-read rejections and missing res.text() on HTTP 401 responses', async () => {
    const listener = vi.fn();
    const unsub = subscribeUnauthorized(listener);
    const failingText = vi.fn(() => Promise.reject(new Error('stream aborted')));

    try {
      fetchMock.mockResolvedValueOnce({
        status: 401,
        text: failingText,
      } as unknown as Response);

      await expect(req('/api/overview')).rejects.toSatisfy((err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        const apiErr = err as ApiError;
        expect(apiErr.status).toBe(401);
        expect(apiErr.message).toBe('UNAUTHORIZED');
        return true;
      });
      expect(failingText).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledTimes(1);

      fetchMock.mockResolvedValueOnce({
        status: 401,
      } as unknown as Response);

      await expect(
        req('/api/auth/login', { method: 'POST', skipUnauthorizedHandler: true })
      ).rejects.toSatisfy((err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        const apiErr = err as ApiError;
        expect(apiErr.status).toBe(401);
        expect(apiErr.message).toBe('UNAUTHORIZED');
        return true;
      });
      expect(listener).toHaveBeenCalledTimes(1);
    } finally {
      unsub();
    }
  });

  it('throws ApiError(403) for CSRF validation failed and allows subsequent valid requests to succeed', async () => {
    fetchMock
      .mockResolvedValueOnce(jsonResponse({ error: 'CSRF validation failed' }, 403))
      .mockResolvedValueOnce(jsonResponse({ ok: true }, 200));

    await expect(req('/api/tasks', { method: 'POST', body: '{}' })).rejects.toSatisfy(
      (err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        const apiErr = err as ApiError;
        expect(apiErr.status).toBe(403);
        expect(apiErr.message).toBe('CSRF validation failed');
        expect(apiErr.body).toEqual({ error: 'CSRF validation failed' });
        return true;
      }
    );

    const recovered = await req<{ ok: boolean }>('/api/tasks', { method: 'POST', body: '{}' });
    expect(recovered).toEqual({ ok: true });
  });

  it('identifies unauthorized errors from ApiError(401), status 401 objects, and UNAUTHORIZED messages', () => {
    expect(isUnauthorizedError(new ApiError('UNAUTHORIZED', 401))).toBe(true);
    expect(isUnauthorizedError(new ApiError('Forbidden', 403))).toBe(false);
    expect(isUnauthorizedError({ status: 401 })).toBe(true);
    expect(isUnauthorizedError(new Error('UNAUTHORIZED'))).toBe(true);
    expect(isUnauthorizedError(new Error('Server error'))).toBe(false);
    expect(isUnauthorizedError(null)).toBe(false);
    expect(isUnauthorizedError('UNAUTHORIZED')).toBe(false);
  });

  it('notifies registered unauthorized listeners on HTTP 401, deduplicates concurrent 401s, and still rejects', async () => {
    const listener = vi.fn();
    const throwingListener = vi.fn(() => {
      throw new Error('listener boom');
    });
    const unsub1 = subscribeUnauthorized(throwingListener);
    const unsub2 = subscribeUnauthorized(listener);

    try {
      fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'expired' }, 401));
      await expect(req('/api/config')).rejects.toSatisfy((err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        expect((err as ApiError).status).toBe(401);
        expect((err as ApiError).message).toBe('UNAUTHORIZED');
        return true;
      });
      expect(throwingListener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledTimes(1);

      // Concurrent 401s in the same microtask batch deduplicate to one notification
      fetchMock.mockImplementation(async () => jsonResponse({ error: 'expired' }, 401));
      const results = await Promise.allSettled([
        req('/api/overview'),
        req('/api/tasks'),
        req('/api/drives'),
      ]);
      expect(results.every((r) => r.status === 'rejected')).toBe(true);
      expect(listener).toHaveBeenCalledTimes(2);
    } finally {
      unsub1();
      unsub2();
    }

    // Unsubscribed listeners are no longer notified
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'expired' }, 401));
    await expect(req('/api/overview')).rejects.toBeInstanceOf(ApiError);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it('skips unauthorized listeners when skipUnauthorizedHandler is true and for authApi.login/logout', async () => {
    const listener = vi.fn();
    const unsub = subscribeUnauthorized(listener);

    try {
      fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'bad credentials' }, 401));
      await expect(
        req('/api/auth/login', { method: 'POST', skipUnauthorizedHandler: true })
      ).rejects.toSatisfy((err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        expect((err as ApiError).status).toBe(401);
        expect((err as ApiError).message).toBe('UNAUTHORIZED');
        return true;
      });
      expect(listener).not.toHaveBeenCalled();
      expect(fetchMock.mock.calls[0][1]).not.toHaveProperty('skipUnauthorizedHandler');

      fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'invalid' }, 401));
      await expect(authApi.login('admin', 'wrong')).rejects.toBeInstanceOf(ApiError);
      expect(listener).not.toHaveBeenCalled();

      fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'expired' }, 401));
      await expect(authApi.logout()).rejects.toBeInstanceOf(ApiError);
      expect(listener).not.toHaveBeenCalled();
    } finally {
      unsub();
    }
  });

  it('notifies server build subscribers only on ok JSON responses and prevents rolling-deploy loops', async () => {
    resetServerBuildTrackerForTest();
    window.sessionStorage.clear();
    const listener = vi.fn();
    const throwingListener = vi.fn(() => {
      throw new Error('subscriber error');
    });
    const unsub1 = subscribeServerBuildChange(throwingListener);
    const unsub2 = subscribeServerBuildChange(listener);

    const makeResp = (body: unknown, status: number, build: string) =>
      new Response(typeof body === 'string' ? body : JSON.stringify(body), {
        status,
        headers: {
          'Content-Type': typeof body === 'string' ? 'text/html' : 'application/json',
          'x-strmflow-build': build,
        },
      });

    try {
      // Initial ok response establishes baseline build without notifying
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v1'));
      await expect(req('/api/overview')).resolves.toEqual({ ok: true });
      expect(listener).not.toHaveBeenCalled();

      // Failed responses (401, 500, non-JSON 200) must NOT trigger build-change notifications
      fetchMock.mockResolvedValueOnce(makeResp({ error: 'expired' }, 401, 'build-v2'));
      await expect(req('/api/overview', { skipUnauthorizedHandler: true })).rejects.toBeInstanceOf(
        ApiError
      );
      fetchMock.mockResolvedValueOnce(makeResp({ error: 'boom' }, 500, 'build-v2'));
      await expect(req('/api/overview')).rejects.toBeInstanceOf(ApiError);
      fetchMock.mockResolvedValueOnce(makeResp('<html>proxy</html>', 200, 'build-v2'));
      await expect(req('/api/overview')).rejects.toBeInstanceOf(ApiError);
      expect(listener).not.toHaveBeenCalled();

      // Successful response with new build notifies subscribers once
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v2'));
      await expect(req('/api/overview')).resolves.toEqual({ ok: true });
      expect(throwingListener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith('build-v2');

      // Alternating headers (v2 -> v1 -> v2) must NOT re-notify
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v1'));
      await req('/api/overview');
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v2'));
      await req('/api/overview');
      expect(listener).toHaveBeenCalledTimes(1);

      // Even after a page reload (tracker reset), persisted sessionStorage stops v1 <-> v2 loops
      resetServerBuildTrackerForTest();
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v2'));
      await req('/api/overview');
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v1'));
      await req('/api/overview');
      expect(listener).toHaveBeenCalledTimes(1);

      // A genuinely new v3 build still notifies once
      fetchMock.mockResolvedValueOnce(makeResp({ ok: true }, 200, 'build-v3'));
      await req('/api/overview');
      expect(listener).toHaveBeenCalledTimes(2);
      expect(listener).toHaveBeenLastCalledWith('build-v3');
    } finally {
      unsub1();
      unsub2();
      resetServerBuildTrackerForTest();
      window.sessionStorage.clear();
    }
  });

  it('guards against duplicate build notifications when sessionStorage throws', async () => {
    resetServerBuildTrackerForTest();
    const getSpy = vi.spyOn(window.sessionStorage, 'getItem').mockImplementation(() => {
      throw new Error('SecurityError');
    });
    const setSpy = vi.spyOn(window.sessionStorage, 'setItem').mockImplementation(() => {
      throw new Error('SecurityError');
    });
    const listener = vi.fn();
    const unsub = subscribeServerBuildChange(listener);

    try {
      fetchMock.mockResolvedValueOnce(
        new Response(JSON.stringify({ ok: true }), {
          status: 200,
          headers: { 'x-strmflow-build': 'v1' },
        })
      );
      await req('/api/overview');

      for (const build of ['v2', 'v1', 'v2']) {
        fetchMock.mockResolvedValueOnce(
          new Response(JSON.stringify({ ok: true }), {
            status: 200,
            headers: { 'x-strmflow-build': build },
          })
        );
        await req('/api/overview');
      }
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith('v2');
    } finally {
      unsub();
      getSpy.mockRestore();
      setSpy.mockRestore();
      resetServerBuildTrackerForTest();
    }
  });

  it('reloadForServerBuild clears caches when available and reloads window.location', async () => {
    const originalLocation = window.location;
    const reloadSpy = vi.fn();
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    const originalCaches = globalThis.caches;
    const deleteSpy = vi.fn(async () => true);
    Object.defineProperty(globalThis, 'caches', {
      configurable: true,
      value: {
        keys: vi.fn(async () => ['cache-a', 'cache-b']),
        delete: deleteSpy,
      },
    });

    try {
      reloadForServerBuild();
      await vi.waitFor(() => {
        expect(reloadSpy).toHaveBeenCalledTimes(1);
      });
      expect(deleteSpy).toHaveBeenCalledWith('cache-a');
      expect(deleteSpy).toHaveBeenCalledWith('cache-b');
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
      Object.defineProperty(globalThis, 'caches', {
        configurable: true,
        value: originalCaches,
      });
    }
  });

  it('ignores blank headers, treats identical builds as no-ops, deduplicates concurrent build changes, and respects legacy sessionStorage guards', async () => {
    const listener = vi.fn();
    const unsub = subscribeServerBuildChange(listener);

    const makeBuildResp = (build?: string) =>
      new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers:
          build === undefined
            ? { 'Content-Type': 'application/json' }
            : { 'Content-Type': 'application/json', 'x-strmflow-build': build },
      });

    try {
      // Seed legacy single-string sessionStorage value before the first request.
      window.sessionStorage.setItem('strmflow_auto_reloaded_build', 'build-legacy');

      // Missing and whitespace-only headers are ignored without recording a baseline.
      fetchMock
        .mockResolvedValueOnce(makeBuildResp())
        .mockResolvedValueOnce(makeBuildResp('   '))
        .mockResolvedValueOnce(makeBuildResp('build-v1'))
        .mockResolvedValueOnce(makeBuildResp('  build-v1  '));

      await req('/api/overview');
      await req('/api/overview');
      await req('/api/overview');
      await req('/api/overview');
      expect(listener).not.toHaveBeenCalled();

      // Switching to a build already present in legacy sessionStorage must not notify.
      fetchMock.mockResolvedValueOnce(makeBuildResp('build-legacy'));
      await req('/api/overview');
      expect(listener).not.toHaveBeenCalled();

      // Concurrent requests observing the same new build deduplicate to a single notification.
      fetchMock.mockImplementation(async () => makeBuildResp('build-v2'));
      const concurrent = await Promise.all([
        req('/api/overview'),
        req('/api/tasks'),
        req('/api/drives'),
      ]);
      expect(concurrent).toEqual([{ ok: true }, { ok: true }, { ok: true }]);
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith('build-v2');

      const persisted = JSON.parse(
        window.sessionStorage.getItem('strmflow_auto_reloaded_build') || '[]'
      ) as string[];
      expect(persisted).toContain('build-legacy');
      expect(persisted).toContain('build-v1');
      expect(persisted).toContain('build-v2');

      // Unsubscribed listener stops receiving subsequent build changes.
      unsub();
      fetchMock.mockResolvedValueOnce(makeBuildResp('build-v3'));
      await req('/api/overview');
      expect(listener).toHaveBeenCalledTimes(1);
    } finally {
      unsub();
    }
  });

  it('reloadForServerBuild still reloads when caches is unavailable, throws synchronously, or rejects', async () => {
    const originalLocation = window.location;
    const originalCaches = globalThis.caches;
    const reloadSpy = vi.fn();

    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      // Cache API missing -> reloads directly.
      Object.defineProperty(globalThis, 'caches', {
        configurable: true,
        value: undefined,
      });
      reloadForServerBuild();
      expect(reloadSpy).toHaveBeenCalledTimes(1);

      // Synchronous caches.keys() throw -> caught and reloads directly.
      Object.defineProperty(globalThis, 'caches', {
        configurable: true,
        value: {
          keys: vi.fn(() => {
            throw new Error('CacheStorage blocked');
          }),
          delete: vi.fn(),
        },
      });
      reloadForServerBuild();
      expect(reloadSpy).toHaveBeenCalledTimes(2);

      // Asynchronous caches.keys() rejection -> caught and reloads in finally.
      Object.defineProperty(globalThis, 'caches', {
        configurable: true,
        value: {
          keys: vi.fn(async () => {
            throw new Error('CacheStorage rejected');
          }),
          delete: vi.fn(),
        },
      });
      reloadForServerBuild();
      await vi.waitFor(() => {
        expect(reloadSpy).toHaveBeenCalledTimes(3);
      });
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
      Object.defineProperty(globalThis, 'caches', {
        configurable: true,
        value: originalCaches,
      });
    }
  });

  it('retries transient TypeError once for idempotent GET requests and does not retry POST', async () => {
    vi.useFakeTimers();
    try {
      fetchMock
        .mockRejectedValueOnce(new TypeError('Failed to fetch'))
        .mockResolvedValueOnce(jsonResponse({ ok: true }));

      const getPromise = req<{ ok: boolean }>('/api/retry-get');
      await vi.advanceTimersByTimeAsync(350);
      await expect(getPromise).resolves.toEqual({ ok: true });
      expect(fetchMock).toHaveBeenCalledTimes(2);

      fetchMock.mockRejectedValueOnce(new TypeError('Failed to fetch'));
      await expect(req('/api/no-retry-post', { method: 'POST', body: '{}' })).rejects.toThrow(
        TypeError
      );
      expect(fetchMock).toHaveBeenCalledTimes(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it('aborts transient retry backoff when AbortSignal fires', async () => {
    vi.useFakeTimers();
    try {
      const controller = new AbortController();
      fetchMock.mockRejectedValueOnce(new TypeError('Failed to fetch'));

      const pending = req('/api/retry-abort', { signal: controller.signal });
      const settled = pending.catch((err: unknown) => err);
      await Promise.resolve();
      controller.abort();
      await vi.advanceTimersByTimeAsync(350);

      const error = await settled;
      expect(isAbortError(error)).toBe(true);
      expect(fetchMock).toHaveBeenCalledTimes(1);

      const customReason = new Error('custom abort reason');
      const abortedController = new AbortController();
      abortedController.abort(customReason);
      fetchMock.mockRejectedValueOnce(new TypeError('Failed to fetch'));
      await expect(req('/api/already-aborted', { signal: abortedController.signal })).rejects.toBe(
        customReason
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it('completes transient retry when an active AbortSignal stays unaborted, retries HEAD, and skips non-TypeError errors', async () => {
    vi.useFakeTimers();
    try {
      const controller = new AbortController();
      fetchMock
        .mockRejectedValueOnce(new TypeError('Temporary reset'))
        .mockResolvedValueOnce(jsonResponse({ ok: true }));

      const getPromise = req<{ ok: boolean }>('/api/retry-with-signal', {
        signal: controller.signal,
      });
      await vi.advanceTimersByTimeAsync(350);
      await expect(getPromise).resolves.toEqual({ ok: true });
      expect(fetchMock).toHaveBeenCalledTimes(2);

      fetchMock
        .mockRejectedValueOnce(new TypeError('Temporary head reset'))
        .mockResolvedValueOnce(new Response('', { status: 200 }));
      const headPromise = req('/api/retry-head', { method: 'HEAD' });
      await vi.advanceTimersByTimeAsync(350);
      await expect(headPromise).resolves.toEqual({});
      expect(fetchMock).toHaveBeenCalledTimes(4);

      fetchMock.mockRejectedValueOnce(new Error('non-network failure'));
      await expect(req('/api/non-typeerror')).rejects.toThrow('non-network failure');
      expect(fetchMock).toHaveBeenCalledTimes(5);

      const abortTypedError = new TypeError('aborted');
      abortTypedError.name = 'AbortError';
      fetchMock.mockRejectedValueOnce(abortTypedError);
      await expect(req('/api/abort-typeerror')).rejects.toBe(abortTypedError);
      expect(fetchMock).toHaveBeenCalledTimes(6);
    } finally {
      vi.useRealTimers();
    }
  });

  it('merges Headers instances and tuple arrays while allowing Content-Type override', async () => {
    fetchMock
      .mockResolvedValueOnce(jsonResponse({ ok: 1 }))
      .mockResolvedValueOnce(jsonResponse({ ok: 2 }));

    const headerInstance = new Headers({
      'X-Request-Id': 'req-1',
      'Content-Type': 'text/plain',
    });
    await req('/api/headers-instance', { headers: headerInstance });
    expect(fetchMock.mock.calls[0][1]?.headers).toEqual({
      'content-type': 'text/plain',
      'x-request-id': 'req-1',
    });

    await req('/api/headers-tuples', {
      headers: [
        ['X-Tuple-Header', 'tuple-val'],
        ['Content-Type', 'application/merge-patch+json'],
      ],
    });
    expect(fetchMock.mock.calls[1][1]?.headers).toEqual({
      'Content-Type': 'application/merge-patch+json',
      'X-Tuple-Header': 'tuple-val',
    });
  });

  it('caps tracked server builds at 16 entries and ignores malformed persisted entries', async () => {
    const listener = vi.fn();
    const unsub = subscribeServerBuildChange(listener);

    const makeBuildResp = (build: string) =>
      new Response(JSON.stringify({ ok: true }), {
        status: 200,
        headers: { 'Content-Type': 'application/json', 'x-strmflow-build': build },
      });

    try {
      window.sessionStorage.setItem(
        'strmflow_auto_reloaded_build',
        JSON.stringify(['  seeded-1  ', '', 123, null, 'seeded-2'])
      );

      for (let i = 1; i <= 18; i += 1) {
        fetchMock.mockResolvedValueOnce(makeBuildResp(`build-${i}`));
        await req('/api/overview');
      }

      const persisted = JSON.parse(
        window.sessionStorage.getItem('strmflow_auto_reloaded_build') || '[]'
      ) as string[];
      expect(persisted).toHaveLength(16);
      expect(persisted[0]).toBe('build-3');
      expect(persisted[15]).toBe('build-18');
      expect(persisted).not.toContain('seeded-1');
      expect(persisted).not.toContain('build-1');

      // Evicted oldest build can notify again if seen later.
      const prevCalls = listener.mock.calls.length;
      fetchMock.mockResolvedValueOnce(makeBuildResp('build-1'));
      await req('/api/overview');
      expect(listener).toHaveBeenCalledTimes(prevCalls + 1);
      expect(listener).toHaveBeenLastCalledWith('build-1');
    } finally {
      unsub();
    }
  });

  it('identifies TimeoutError objects and ApiError(408, TIMEOUT)', () => {
    expect(isTimeoutError(new ApiError('请求超时（>500ms）', 408, 'TIMEOUT'))).toBe(true);
    expect(isTimeoutError(new ApiError('Request Timeout', 408))).toBe(false);
    expect(isTimeoutError({ name: 'TimeoutError' })).toBe(true);
    expect(isTimeoutError(new Error('Network error'))).toBe(false);
    expect(isTimeoutError(null)).toBe(false);
  });

  it('aborts hung requests after timeoutMs with ApiError(408) without retrying and strips timeoutMs from fetch init', async () => {
    vi.useFakeTimers();
    try {
      fetchMock.mockImplementationOnce((_input, init) => {
        const signal = init?.signal;
        return new Promise((_resolve, reject) => {
          signal?.addEventListener('abort', () => {
            reject(new DOMException('Aborted', 'AbortError'));
          });
        });
      });

      const pending = req('/api/slow', { timeoutMs: 250 });
      const settled = pending.catch((err: unknown) => err);
      await vi.advanceTimersByTimeAsync(250);

      const err = await settled;
      expect(err).toBeInstanceOf(ApiError);
      expect(isTimeoutError(err)).toBe(true);
      expect((err as ApiError).status).toBe(408);
      expect((err as ApiError).message).toContain('250ms');
      expect(fetchMock).toHaveBeenCalledTimes(1);
      expect(fetchMock.mock.calls[0][1]).not.toHaveProperty('timeoutMs');
    } finally {
      vi.useRealTimers();
    }
  });

  it('propagates caller AbortSignal before timeoutMs and handles already-aborted signal with timeoutMs', async () => {
    vi.useFakeTimers();
    try {
      const controller = new AbortController();
      fetchMock.mockImplementationOnce((_input, init) => {
        const signal = init?.signal;
        return new Promise((_resolve, reject) => {
          signal?.addEventListener('abort', () => {
            reject(new DOMException('Aborted', 'AbortError'));
          });
        });
      });

      const pending = req('/api/slow-abort', { signal: controller.signal, timeoutMs: 1000 });
      const settled = pending.catch((err: unknown) => err);
      await Promise.resolve();
      controller.abort();
      await vi.advanceTimersByTimeAsync(100);

      const err = await settled;
      expect(isAbortError(err)).toBe(true);
      expect(isTimeoutError(err)).toBe(false);

      const alreadyAborted = new AbortController();
      alreadyAborted.abort();
      fetchMock.mockRejectedValueOnce(new DOMException('Aborted', 'AbortError'));
      const alreadyErr = await req('/api/already-aborted-timeout', {
        signal: alreadyAborted.signal,
        timeoutMs: 1000,
      }).catch((e: unknown) => e);
      expect(isAbortError(alreadyErr)).toBe(true);
      expect(isTimeoutError(alreadyErr)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('handles timeout and abort during response body reading and skips default Content-Type for FormData', async () => {
    vi.useFakeTimers();
    try {
      fetchMock.mockImplementationOnce((_input, init) => {
        const signal = init?.signal;
        const fakeRes = {
          status: 200,
          ok: true,
          statusText: 'OK',
          headers: new Headers(),
          text: () =>
            new Promise<string>((_resolve, reject) => {
              signal?.addEventListener('abort', () => {
                reject(new DOMException('Aborted', 'AbortError'));
              });
            }),
        } as unknown as Response;
        return Promise.resolve(fakeRes);
      });

      const bodyTimeout = req('/api/body-timeout', { timeoutMs: 150 });
      const settledTimeout = bodyTimeout.catch((err: unknown) => err);
      await vi.advanceTimersByTimeAsync(150);
      expect(isTimeoutError(await settledTimeout)).toBe(true);

      const ctrl = new AbortController();
      fetchMock.mockImplementationOnce((_input, init) => {
        const signal = init?.signal;
        const fakeRes = {
          status: 200,
          ok: true,
          statusText: 'OK',
          headers: new Headers(),
          text: () =>
            new Promise<string>((_resolve, reject) => {
              if (signal?.aborted) {
                reject(new DOMException('Aborted', 'AbortError'));
                return;
              }
              signal?.addEventListener('abort', () => {
                reject(new DOMException('Aborted', 'AbortError'));
              });
            }),
        } as unknown as Response;
        return Promise.resolve(fakeRes);
      });

      const bodyAbort = req('/api/body-abort', { signal: ctrl.signal });
      const settledAbort = bodyAbort.catch((err: unknown) => err);
      await Promise.resolve();
      await Promise.resolve();
      ctrl.abort();
      expect(isAbortError(await settledAbort)).toBe(true);

      fetchMock.mockResolvedValueOnce(jsonResponse({ uploaded: true }));
      const form = new FormData();
      form.append('file', 'hello');
      await req('/api/upload', { method: 'POST', body: form });
      const lastInit = fetchMock.mock.calls[fetchMock.mock.calls.length - 1][1];
      expect(lastInit?.headers).toEqual({});
    } finally {
      vi.useRealTimers();
    }
  });

  it('handles empty 204 and 205 responses cleanly and still observes x-strmflow-build headers', async () => {
    const listener = vi.fn();
    const unsub = subscribeServerBuildChange(listener);
    try {
      fetchMock
        .mockResolvedValueOnce(
          new Response(null, { status: 204, headers: { 'x-strmflow-build': 'build-a' } })
        )
        .mockResolvedValueOnce(
          new Response(null, { status: 205, headers: { 'x-strmflow-build': 'build-b' } })
        );

      await expect(req('/api/items/1', { method: 'DELETE' })).resolves.toEqual({});
      await expect(req('/api/items/reset', { method: 'POST' })).resolves.toEqual({});
      expect(listener).toHaveBeenCalledTimes(1);
      expect(listener).toHaveBeenCalledWith('build-b');
    } finally {
      unsub();
    }
  });

  it('extracts nested error.message, detail, and string JSON errors while avoiding raw JSON dumps on empty error objects', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: { message: '  配额已耗尽  ' } }, 429));
    await expect(req('/api/quota')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).status).toBe(429);
      expect((err as ApiError).message).toBe('配额已耗尽');
      return true;
    });

    fetchMock.mockResolvedValueOnce(jsonResponse({ detail: '  上游响应格式异常  ' }, 502));
    await expect(req('/api/upstream')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).status).toBe(502);
      expect((err as ApiError).message).toBe('上游响应格式异常');
      return true;
    });

    fetchMock.mockResolvedValueOnce(jsonResponse('  直接字符串错误  ', 400));
    await expect(req('/api/string-err')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).message).toBe('直接字符串错误');
      return true;
    });

    fetchMock.mockResolvedValueOnce(
      new Response(JSON.stringify({ code: 'E_FAIL', secret_token: 'super-secret' }), {
        status: 500,
        statusText: 'Internal Server Error',
        headers: { 'Content-Type': 'application/json' },
      })
    );
    await expect(req('/api/raw-json-err')).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      const apiErr = err as ApiError;
      expect(apiErr.message).toBe('HTTP 500 Internal Server Error');
      expect(apiErr.message).not.toContain('super-secret');
      expect(apiErr.body).toEqual({ code: 'E_FAIL', secret_token: '[REDACTED]' });
      return true;
    });
  });

  it('redacts sensitive fields recursively in structured JSON ApiError bodies while preserving safe fields', async () => {
    fetchMock.mockResolvedValueOnce(
      jsonResponse(
        {
          error: '校验失败',
          token_count: 3,
          password: 'pw',
          client_secret: 'cs',
          refresh_token: 'rt',
          api_key: 'ak',
          sa_private_key: 'pk',
          headers: {
            Authorization: 'Bearer xyz',
            Cookie: 'session=abc',
            'X-Trace-Id': 'trace-1',
          },
          items: [{ access_token: 'at', name: 'safe' }],
        },
        400
      )
    );

    await expect(req('/api/accounts', { method: 'POST', body: '{}' })).rejects.toSatisfy(
      (err: unknown) => {
        expect(err).toBeInstanceOf(ApiError);
        const apiErr = err as ApiError;
        expect(apiErr.message).toBe('校验失败');
        expect(apiErr.body).toEqual({
          error: '校验失败',
          token_count: 3,
          password: '[REDACTED]',
          client_secret: '[REDACTED]',
          refresh_token: '[REDACTED]',
          api_key: '[REDACTED]',
          sa_private_key: '[REDACTED]',
          headers: {
            Authorization: '[REDACTED]',
            Cookie: '[REDACTED]',
            'X-Trace-Id': 'trace-1',
          },
          items: [{ access_token: '[REDACTED]', name: 'safe' }],
        });
        return true;
      }
    );
  });

  it('normalizes timeout and abort errors occurring during transient retry backoff and retry fetch', async () => {
    vi.useFakeTimers();
    try {
      // Timeout fires during the 350ms backoff window.
      fetchMock.mockRejectedValueOnce(new TypeError('Failed to fetch'));
      const backoffTimeout = req('/api/retry-backoff-timeout', { timeoutMs: 200 }).catch(
        (err: unknown) => err
      );
      await vi.advanceTimersByTimeAsync(200);
      const backoffErr = await backoffTimeout;
      expect(isTimeoutError(backoffErr)).toBe(true);
      expect(fetchMock).toHaveBeenCalledTimes(1);

      // Timeout fires while the second (retry) fetch attempt is in flight.
      fetchMock
        .mockRejectedValueOnce(new TypeError('Failed to fetch'))
        .mockImplementationOnce((_input, init) => {
          const signal = init?.signal;
          return new Promise((_resolve, reject) => {
            signal?.addEventListener('abort', () => {
              reject(new DOMException('Aborted', 'AbortError'));
            });
          });
        });

      const retryTimeout = req('/api/retry-fetch-timeout', { timeoutMs: 500 }).catch(
        (err: unknown) => err
      );
      await vi.advanceTimersByTimeAsync(350);
      await vi.advanceTimersByTimeAsync(150);
      const retryErr = await retryTimeout;
      expect(isTimeoutError(retryErr)).toBe(true);
      expect(fetchMock).toHaveBeenCalledTimes(3);

      // Caller aborts while the second (retry) fetch attempt is in flight.
      const controller = new AbortController();
      fetchMock
        .mockRejectedValueOnce(new TypeError('Failed to fetch'))
        .mockImplementationOnce((_input, init) => {
          const signal = init?.signal;
          return new Promise((_resolve, reject) => {
            signal?.addEventListener('abort', () => {
              reject(new DOMException('Aborted', 'AbortError'));
            });
          });
        });

      const retryAbort = req('/api/retry-fetch-abort', { signal: controller.signal }).catch(
        (err: unknown) => err
      );
      await vi.advanceTimersByTimeAsync(350);
      controller.abort();
      const abortErr = await retryAbort;
      expect(isAbortError(abortErr)).toBe(true);
      expect(isTimeoutError(abortErr)).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('pickRequestOptions forwards only defined signal and timeoutMs fields', () => {
    const controller = new AbortController();
    expect(pickRequestOptions()).toEqual({});
    expect(pickRequestOptions({})).toEqual({});
    expect(pickRequestOptions({ signal: controller.signal })).toEqual({
      signal: controller.signal,
    });
    expect(pickRequestOptions({ timeoutMs: 1500 })).toEqual({ timeoutMs: 1500 });
    expect(pickRequestOptions({ signal: controller.signal, timeoutMs: 1500 })).toEqual({
      signal: controller.signal,
      timeoutMs: 1500,
    });
  });
});
