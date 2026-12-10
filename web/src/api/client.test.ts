import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../test/fixtures';
import { fetchMock } from '../test/setup';
import { authApi } from './auth';
import {
  ApiError,
  isAbortError,
  isUnauthorizedError,
  purgeLegacyStoredToken,
  req,
  subscribeUnauthorized,
} from './client';

describe('api/client helpers', () => {
  afterEach(() => {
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
});
