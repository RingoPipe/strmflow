import { describe, expect, it } from 'vitest';
import { api, getStoredToken, setStoredToken, withAuthToken } from './api';
import { fetchMock } from './test/setup';
import { jsonResponse } from './test/fixtures';

describe('api token helpers', () => {
  it('stores, retrieves, and clears token in localStorage', () => {
    expect(getStoredToken()).toBe('');

    setStoredToken('secret-tok-123');
    expect(getStoredToken()).toBe('secret-tok-123');
    expect(localStorage.getItem('strmflow_token')).toBe('secret-tok-123');

    setStoredToken('');
    expect(getStoredToken()).toBe('');
    expect(localStorage.getItem('strmflow_token')).toBeNull();
  });

  it('appends URL-encoded token with ? or & in withAuthToken', () => {
    expect(withAuthToken(undefined)).toBeUndefined();
    expect(withAuthToken(null)).toBeUndefined();
    expect(withAuthToken('')).toBeUndefined();

    // Without token stored, returns URL unchanged
    expect(withAuthToken('/api/events')).toBe('/api/events');
    expect(withAuthToken('/api/fm/download?id=1')).toBe('/api/fm/download?id=1');

    setStoredToken('a+b/c=1&x');
    expect(withAuthToken('/api/events')).toBe(
      `/api/events?token=${encodeURIComponent('a+b/c=1&x')}`
    );
    expect(withAuthToken('/api/fm/download?id=1')).toBe(
      `/api/fm/download?id=1&token=${encodeURIComponent('a+b/c=1&x')}`
    );
  });
});

describe('api req() wrapper', () => {
  it('injects Authorization Bearer header when token is present and omits it otherwise', async () => {
    fetchMock.mockResolvedValueOnce(jsonResponse({ auth_enabled: true, username: 'admin' }));
    const res1 = await api.authStatus();
    expect(res1).toEqual({ auth_enabled: true, username: 'admin' });
    const [, init1] = fetchMock.mock.calls[0];
    expect((init1?.headers as Record<string, string>)['Authorization']).toBeUndefined();
    expect((init1?.headers as Record<string, string>)['Content-Type']).toBe('application/json');
    expect(init1?.cache).toBe('no-store');

    setStoredToken('jwt-token-xyz');
    fetchMock.mockResolvedValueOnce(jsonResponse({ auth_enabled: true, username: 'admin' }));
    await api.authStatus();
    const [, init2] = fetchMock.mock.calls[1];
    expect((init2?.headers as Record<string, string>)['Authorization']).toBe(
      'Bearer jwt-token-xyz'
    );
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
