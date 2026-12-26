import { describe, expect, it, vi } from 'vitest';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeApproval,
  makeConfig,
  makeDrive,
  makeFmEntry,
  makeMedium,
  makeOverview,
  makePool,
  makeTask,
  makeWorkflow,
} from './fixtures';
import { matchMediaMock, MemoryStorage, MockEventSource } from './setup';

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

  it('parses Request object bodies, avoids Object.prototype collisions, and prefers exact method+query matches', async () => {
    const calls = installFetchRouter({
      'POST /api/items?mode=fast': (req) => ({ matched: 'exact', body: req.body }),
      'POST /api/items': (req) => ({ matched: 'path', body: req.body }),
      '/api/items': () => ({ matched: 'any-method' }),
    });

    const jsonReq = new Request('http://localhost/api/items?mode=fast', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: 7 }),
    });
    const exactResp = await fetch(jsonReq);
    expect(await exactResp.json()).toEqual({ matched: 'path', body: { id: 7 } });
    expect(calls[0].body).toEqual({ id: 7 });

    const relativeExactResp = await fetch('/api/items?mode=fast', {
      method: 'POST',
      body: JSON.stringify({ id: 8 }),
    });
    expect(await relativeExactResp.json()).toEqual({ matched: 'exact', body: { id: 8 } });

    const textReq = new Request('http://localhost/api/items', {
      method: 'POST',
      body: 'plain-payload',
    });
    const textResp = await fetch(textReq);
    expect(await textResp.json()).toEqual({ matched: 'path', body: 'plain-payload' });

    const getResp = await fetch('/api/items');
    expect(await getResp.json()).toEqual({ matched: 'any-method' });

    await expect(fetch('toString')).rejects.toThrow('No mock route for GET toString');
    await expect(fetch('constructor')).rejects.toThrow('No mock route for GET constructor');
  });
});

describe('fixture factories', () => {
  it('produce isolated typed instances and apply overrides cleanly', () => {
    const cfgA = makeConfig({ google: { ...makeConfig().google, qps_limit: 20 } });
    const cfgB = makeConfig();
    expect(cfgA.google.qps_limit).toBe(20);
    expect(cfgB.google.qps_limit).toBe(5);

    const poolA = makePool();
    const poolB = makePool({ name: 'Pool B' });
    poolA.account_ids.push('sa-3');
    expect(poolB.account_ids).toEqual(['sa-1', 'sa-2']);
    expect(poolB.name).toBe('Pool B');

    const overview = makeOverview({ total_tasks: 5 });
    expect(overview.total_tasks).toBe(5);
    expect(makeOverview().total_tasks).toBe(1);

    expect(makeAccount({ email: 'ops@example.com' }).email).toBe('ops@example.com');
    expect(makeDrive({ drive_name: 'TV' }).drive_name).toBe('TV');
    expect(makeTask({ name: 'Shows' }).name).toBe('Shows');
    expect(makeApproval({ id: 'batch-9' }).id).toBe('batch-9');
    expect(makeWorkflow({ enabled: false }).enabled).toBe(false);
    expect(makeMedium({ read_only: true }).read_only).toBe(true);
    expect(makeFmEntry({ is_dir: true }).is_dir).toBe(true);
  });
});

describe('deterministic setup/teardown isolation', () => {
  let leakedEventSource: MockEventSource | null = null;

  it('mutates timers, storage, DOM, EventSource, and matchMedia without leaking to later tests', () => {
    vi.useFakeTimers();
    localStorage.setItem('leaked-key', '1');
    sessionStorage.setItem('leaked-session', '1');
    document.documentElement.classList.add('dark');
    document.documentElement.setAttribute('data-theme', 'carbon-dark');
    document.body.setAttribute('data-scroll-locked', '1');
    const stray = document.createElement('div');
    stray.id = 'stray-portal';
    document.body.appendChild(stray);

    leakedEventSource = new MockEventSource('/api/events');
    expect(leakedEventSource.closed).toBe(false);

    vi.restoreAllMocks();
    Object.defineProperty(window, 'matchMedia', {
      value: undefined,
      configurable: true,
      writable: true,
    });
  });

  it('observes clean timers, storage, DOM, closed EventSources, and working matchMedia', async () => {
    expect(vi.isFakeTimers()).toBe(false);
    expect(localStorage.getItem('leaked-key')).toBeNull();
    expect(sessionStorage.getItem('leaked-session')).toBeNull();
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(document.documentElement.getAttribute('data-theme')).toBeNull();
    expect(document.body.getAttribute('data-scroll-locked')).toBeNull();
    expect(document.getElementById('stray-portal')).toBeNull();
    expect(leakedEventSource?.closed).toBe(true);
    expect(MockEventSource.instances).toHaveLength(0);

    const mql = window.matchMedia('(prefers-color-scheme: dark)');
    expect(mql.matches).toBe(false);
    expect(mql.media).toBe('(prefers-color-scheme: dark)');
    expect(mql.dispatchEvent(new Event('change'))).toBe(false);
    expect(matchMediaMock).toHaveBeenCalledTimes(1);

    await expect(fetch('/api/unexpected')).rejects.toThrow(
      'Unexpected unmocked fetch call to /api/unexpected'
    );
  });

  it('preserves shared mock singletons across vi.resetModules() dynamic imports', async () => {
    vi.resetModules();
    const reloadedSetup = await import('./setup');
    expect(reloadedSetup.matchMediaMock).toBe(matchMediaMock);
    expect(reloadedSetup.fetchMock).toBe(globalThis.fetch);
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
