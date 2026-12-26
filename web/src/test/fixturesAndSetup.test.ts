import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, jsonResponse } from './fixtures';
import { MemoryStorage, MockEventSource } from './setup';

describe('jsonResponse helper', () => {
  it('serializes JSON payloads with application/json header by default', async () => {
    const resp = jsonResponse({ ok: true, count: 3 }, 201);
    expect(resp.status).toBe(201);
    expect(resp.headers.get('content-type')).toBe('application/json');
    expect(await resp.json()).toEqual({ ok: true, count: 3 });
  });

  it('produces an empty body for undefined payloads', async () => {
    const resp = jsonResponse(undefined, 200);
    expect(await resp.text()).toBe('');
  });

  it('produces null-body responses for 204, 205, and 304 status codes', async () => {
    for (const status of [204, 205, 304]) {
      const resp = jsonResponse({ ignored: true }, status);
      expect(resp.status).toBe(status);
      expect(await resp.text()).toBe('');
    }
  });
});

describe('installFetchRouter helper', () => {
  it('routes string, URL, and Request inputs while preserving method, headers, and parsed body', async () => {
    const calls = installFetchRouter({
      'POST /api/items': (req) => ({ created: req.body?.name ?? null }),
      'PUT /api/raw': (req) => ({ raw: req.body }),
      '/api/list': () => ['a', 'b'],
    });

    const postResp = await fetch('/api/items?dry_run=1#section', {
      method: 'post',
      headers: [['X-Trace', 'abc']],
      body: JSON.stringify({ name: 'Movies' }),
    });
    expect(await postResp.json()).toEqual({ created: 'Movies' });

    const reqObj = new Request('http://localhost/api/items', {
      method: 'POST',
      headers: { 'X-Custom': 'from-request' },
    });
    await fetch(reqObj);

    const rawResp = await fetch(new URL('http://localhost/api/raw'), {
      method: 'PUT',
      headers: new Headers({ 'X-Mode': 'plain' }),
      body: 'not-valid-json',
    });
    expect(await rawResp.json()).toEqual({ raw: 'not-valid-json' });

    const form = new FormData();
    form.append('file', 'sample');
    await fetch('/api/list?page=2', { method: 'GET', body: form });

    expect(calls[0]).toMatchObject({
      method: 'POST',
      headers: { 'X-Trace': 'abc' },
      body: { name: 'Movies' },
    });
    expect(calls[1].method).toBe('POST');
    expect(calls[1].headers['x-custom']).toBe('from-request');
    expect(calls[2].headers['x-mode']).toBe('plain');
    expect(calls[2].body).toBe('not-valid-json');
    expect(calls[3].body).toBe(form);
  });

  it('uses fallback handler when provided and throws a descriptive error when unmatched', async () => {
    installFetchRouter({}, (req) => jsonResponse({ fallback: req.url }, 202));
    const resp = await fetch('/api/unknown');
    expect(resp.status).toBe(202);
    expect(await resp.json()).toEqual({ fallback: '/api/unknown' });

    installFetchRouter({});
    await expect(fetch('/api/missing', { method: 'DELETE' })).rejects.toThrow(
      'No mock route for DELETE /api/missing'
    );
  });
});

describe('MemoryStorage test double', () => {
  it('supports set, get, key, length, remove, and clear with stringified keys', () => {
    const storage = new MemoryStorage();
    expect(storage.length).toBe(0);
    expect(storage.getItem('missing')).toBeNull();
    expect(storage.key(0)).toBeNull();
    expect(storage.key(-1)).toBeNull();

    storage.setItem('theme', 'fog-light');
    storage.setItem('count', String(42));
    expect(storage.length).toBe(2);
    expect(storage.getItem('theme')).toBe('fog-light');
    expect(storage.key(0)).toBe('theme');
    expect(storage.key(1)).toBe('count');
    expect(storage.key(2)).toBeNull();

    storage.removeItem('theme');
    expect(storage.length).toBe(1);
    expect(storage.getItem('theme')).toBeNull();

    storage.clear();
    expect(storage.length).toBe(0);
  });
});

describe('MockEventSource test double', () => {
  it('dispatches open, message, and error events to both on* handlers and addEventListener listeners', () => {
    const es = new MockEventSource('/api/events');
    const onOpen = vi.fn();
    const onMessage = vi.fn();
    const onError = vi.fn();
    const listenerFn = vi.fn();
    const listenerObj = { handleEvent: vi.fn() };

    es.onopen = onOpen;
    es.onmessage = onMessage;
    es.onerror = onError;
    es.addEventListener('message', listenerFn);
    es.addEventListener('message', listenerObj);
    es.addEventListener('message', null);

    es.emitOpen();
    expect(es.readyState).toBe(MockEventSource.OPEN);
    expect(onOpen).toHaveBeenCalledTimes(1);

    es.emitMessage({ type: 'ping' });
    expect(onMessage).toHaveBeenCalledTimes(1);
    expect(listenerFn).toHaveBeenCalledTimes(1);
    expect(listenerObj.handleEvent).toHaveBeenCalledTimes(1);
    expect((listenerFn.mock.calls[0][0] as MessageEvent).data).toBe('{"type":"ping"}');

    es.removeEventListener('message', listenerFn);
    es.emitMessage('plain-text');
    expect(listenerFn).toHaveBeenCalledTimes(1);
    expect(listenerObj.handleEvent).toHaveBeenCalledTimes(2);
    expect((listenerObj.handleEvent.mock.calls[1][0] as MessageEvent).data).toBe('plain-text');

    es.emitError();
    expect(onError).toHaveBeenCalledTimes(1);

    es.close();
    expect(es.closed).toBe(true);
    expect(es.readyState).toBe(MockEventSource.CLOSED);
  });
});
