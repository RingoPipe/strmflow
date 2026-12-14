import { describe, expect, it } from 'vitest';
import { authApi } from './api/auth';
import { ApiError, purgeLegacyStoredToken } from './api/client';
import { fileManagerApi } from './api/filemanager';
import { fetchMock } from './test/setup';
import { installFetchRouter, jsonResponse, makeOverview } from './test/fixtures';

describe('api legacy token cleanup', () => {
  it('purges legacy strmflow_token from localStorage on demand and during login/logout', async () => {
    localStorage.setItem('strmflow_token', 'legacy-secret-tok');
    purgeLegacyStoredToken();
    expect(localStorage.getItem('strmflow_token')).toBeNull();

    localStorage.setItem('strmflow_token', 'legacy-before-login');
    fetchMock.mockResolvedValueOnce(jsonResponse({ ok: true, username: 'admin' }));
    const loginRes = await authApi.login('admin', 'secret');
    expect(loginRes).toEqual({ ok: true, username: 'admin' });
    expect(localStorage.getItem('strmflow_token')).toBeNull();

    localStorage.setItem('strmflow_token', 'legacy-before-logout');
    fetchMock.mockResolvedValueOnce(jsonResponse({ ok: true }));
    const logoutRes = await authApi.logout();
    expect(logoutRes).toEqual({ ok: true });
    expect(localStorage.getItem('strmflow_token')).toBeNull();
  });
});

describe('api req() wrapper', () => {
  it('sends same-origin credentials and no-store cache without Authorization header', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ auth_enabled: true }));
    const res = await authApi.authStatus();
    expect(res).toEqual({ auth_enabled: true });
    expect(res.username).toBeUndefined();
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/auth/status');
    expect((init?.headers as Record<string, string>)['Authorization']).toBeUndefined();
    expect((init?.headers as Record<string, string>)['Content-Type']).toBe('application/json');
    expect(init?.cache).toBe('no-store');
    expect(init?.credentials).toBe('same-origin');
  });

  it('throws UNAUTHORIZED on HTTP 401', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: 'invalid token' }, 401));
    await expect(authApi.getOverview()).rejects.toThrow('UNAUTHORIZED');
  });

  it('propagates JSON error message or falls back to HTTP status on non-OK responses', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: '目录不存在' }, 400));
    await expect(authApi.getConfig()).rejects.toThrow('目录不存在');

    fetchMock.mockResolvedValueOnce(jsonResponse({}, 502));
    await expect(authApi.getConfig()).rejects.toThrow('HTTP 502');
  });

  it('handles empty response bodies without JSON parse failure', async () => {
    fetchMock.mockResolvedValueOnce(new Response('', { status: 200 }));
    const result = await authApi.pauseJob('job-1');
    expect(result).toEqual({});
  });

  it('guards JSON.parse on non-JSON HTTP error responses with HTTP status', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response('<html><head><title>502 Bad Gateway</title></head><body>nginx</body></html>', {
        status: 502,
        statusText: 'Bad Gateway',
        headers: { 'Content-Type': 'text/html' },
      })
    );
    await expect(authApi.getOverview()).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect(err).not.toBeInstanceOf(SyntaxError);
      expect((err as ApiError).status).toBe(502);
      expect((err as ApiError).message).toContain('502');
      return true;
    });

    fetchMock.mockResolvedValueOnce(
      new Response('Upstream service unavailable', {
        status: 503,
        statusText: 'Service Unavailable',
        headers: { 'Content-Type': 'text/plain' },
      })
    );
    await expect(authApi.getConfig()).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect((err as ApiError).status).toBe(503);
      expect((err as ApiError).message).toContain('HTTP 503');
      expect((err as ApiError).message).toContain('Upstream service unavailable');
      return true;
    });
  });

  it('guards JSON.parse on non-JSON HTTP 200 responses with clear ApiError', async () => {
    fetchMock.mockResolvedValueOnce(
      new Response('<html><title>Proxy Login</title></html>', {
        status: 200,
        headers: { 'Content-Type': 'text/html' },
      })
    );
    await expect(authApi.getOverview()).rejects.toSatisfy((err: unknown) => {
      expect(err).toBeInstanceOf(ApiError);
      expect(err).not.toBeInstanceOf(SyntaxError);
      expect((err as ApiError).status).toBe(200);
      expect((err as ApiError).message).toContain('HTTP 200');
      expect((err as ApiError).message).toContain('Proxy Login');
      return true;
    });
  });

  it('aliases fmGenerateStrm to fmSync posting to /api/fm/sync', async () => {
    expect(fileManagerApi.fmGenerateStrm).toBe(fileManagerApi.fmSync);
    const payload = { drive_id: 'drv-1', item_ids: ['node-1'] };
    fetchMock.mockResolvedValueOnce(
      jsonResponse({
        dry_run: false,
        output_dir: '/strm',
        succeeded: 1,
        failed: 0,
        strm_created: 1,
        strm_updated: 0,
        meta_downloaded: 0,
        meta_uploaded: 0,
        skipped: 0,
        messages: [],
        errors: [],
      })
    );
    const res = await fileManagerApi.fmGenerateStrm(payload);
    expect(res.strm_created).toBe(1);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/fm/sync');
    expect(init?.method).toBe('POST');
    expect(init?.body).toBe(JSON.stringify(payload));
  });

  it('requests /api/overview?summary=true from authApi.getOverview and matches path-based mocks', async () => {
    const overview = makeOverview({ total_accounts: 3, total_drives: 4 });
    const calls = installFetchRouter({
      'GET /api/overview': () => overview,
    });
    const res = await authApi.getOverview();
    expect(res).toEqual(overview);
    expect(calls).toHaveLength(1);
    expect(calls[0].method).toBe('GET');
    expect(calls[0].url).toBe('/api/overview?summary=true');
  });
});
