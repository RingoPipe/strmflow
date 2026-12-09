import { describe, expect, it } from 'vitest';
import { api, purgeLegacyStoredToken } from './api';
import { fetchMock } from './test/setup';
import { jsonResponse } from './test/fixtures';

describe('api legacy token cleanup', () => {
  it('purges legacy strmflow_token from localStorage on demand and during login/logout', async () => {
    localStorage.setItem('strmflow_token', 'legacy-secret-tok');
    purgeLegacyStoredToken();
    expect(localStorage.getItem('strmflow_token')).toBeNull();

    localStorage.setItem('strmflow_token', 'legacy-before-login');
    fetchMock.mockResolvedValueOnce(jsonResponse({ ok: true, username: 'admin' }));
    const loginRes = await api.login('admin', 'secret');
    expect(loginRes).toEqual({ ok: true, username: 'admin' });
    expect(localStorage.getItem('strmflow_token')).toBeNull();

    localStorage.setItem('strmflow_token', 'legacy-before-logout');
    fetchMock.mockResolvedValueOnce(jsonResponse({ ok: true }));
    const logoutRes = await api.logout();
    expect(logoutRes).toEqual({ ok: true });
    expect(localStorage.getItem('strmflow_token')).toBeNull();
  });
});

describe('api req() wrapper', () => {
  it('sends same-origin credentials and no-store cache without Authorization header', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ auth_enabled: true }));
    const res = await api.authStatus();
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
    await expect(api.getOverview()).rejects.toThrow('UNAUTHORIZED');
  });

  it('propagates JSON error message or falls back to HTTP status on non-OK responses', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ error: '目录不存在' }, 400));
    await expect(api.getConfig()).rejects.toThrow('目录不存在');

    fetchMock.mockResolvedValueOnce(jsonResponse({}, 502));
    await expect(api.getConfig()).rejects.toThrow('HTTP 502');
  });

  it('handles empty response bodies without JSON parse failure', async () => {
    fetchMock.mockResolvedValueOnce(new Response('', { status: 200 }));
    const result = await api.pauseJob('job-1');
    expect(result).toEqual({});
  });
});
