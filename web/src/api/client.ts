const LEGACY_TOKEN_KEY = 'strmflow_token';
const BUILD_RELOAD_GUARD_KEY = 'strmflow_auto_reloaded_build';
const MAX_TRACKED_SERVER_BUILDS = 16;

let observedServerBuildId: string | null = null;
const seenServerBuilds = new Set<string>();
const serverBuildChangeListeners = new Set<(nextBuild: string) => void>();

function readPersistedSeenBuilds(): string[] {
  if (typeof window === 'undefined') return [];
  try {
    const raw = window.sessionStorage?.getItem(BUILD_RELOAD_GUARD_KEY);
    if (!raw) return [];
    try {
      const parsed: unknown = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        return parsed
          .filter((item): item is string => typeof item === 'string' && item.trim().length > 0)
          .map((item) => item.trim())
          .slice(-MAX_TRACKED_SERVER_BUILDS);
      }
    } catch {
      // Support legacy single-string sessionStorage value from earlier builds.
    }
    const trimmed = raw.trim();
    return trimmed ? [trimmed] : [];
  } catch {
    // Ignore storage access errors in restricted browsing contexts.
    return [];
  }
}

function trackSeenBuild(buildId: string): void {
  if (seenServerBuilds.has(buildId)) {
    seenServerBuilds.delete(buildId);
  }
  seenServerBuilds.add(buildId);
  while (seenServerBuilds.size > MAX_TRACKED_SERVER_BUILDS) {
    const oldest = seenServerBuilds.values().next().value;
    if (oldest === undefined) break;
    seenServerBuilds.delete(oldest);
  }
}

function persistSeenBuilds(): void {
  if (typeof window === 'undefined') return;
  try {
    const list = Array.from(seenServerBuilds).slice(-MAX_TRACKED_SERVER_BUILDS);
    window.sessionStorage?.setItem(BUILD_RELOAD_GUARD_KEY, JSON.stringify(list));
  } catch {
    // Ignore storage access errors in restricted browsing contexts.
  }
}

export function subscribeServerBuildChange(listener: (nextBuild: string) => void): () => void {
  serverBuildChangeListeners.add(listener);
  return () => {
    serverBuildChangeListeners.delete(listener);
  };
}

export function reloadForServerBuild(): void {
  if (typeof window === 'undefined') return;
  const doReload = () => {
    window.location.reload();
  };
  try {
    if (typeof caches !== 'undefined' && typeof caches.keys === 'function') {
      void caches
        .keys()
        .then((keys) => Promise.all(keys.map((key) => caches.delete(key))))
        .catch(() => undefined)
        .finally(doReload);
      return;
    }
  } catch {
    // Ignore Cache API errors and reload directly.
  }
  doReload();
}

function handleServerBuildHeader(buildHeader: string | null | undefined): void {
  const nextBuild = buildHeader?.trim();
  if (!nextBuild) return;
  if (observedServerBuildId === null) {
    for (const persisted of readPersistedSeenBuilds()) {
      trackSeenBuild(persisted);
    }
    observedServerBuildId = nextBuild;
    trackSeenBuild(nextBuild);
    return;
  }
  if (observedServerBuildId === nextBuild) {
    return;
  }
  observedServerBuildId = nextBuild;
  if (seenServerBuilds.has(nextBuild)) {
    return;
  }
  trackSeenBuild(nextBuild);
  persistSeenBuilds();
  for (const listener of Array.from(serverBuildChangeListeners)) {
    try {
      listener(nextBuild);
    } catch {
      // Isolate listener errors so successful API responses still resolve.
    }
  }
}

export function resetServerBuildTrackerForTest(): void {
  observedServerBuildId = null;
  seenServerBuilds.clear();
}

export function purgeLegacyStoredToken(): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(LEGACY_TOKEN_KEY);
    }
  } catch {
    // Ignore storage access errors in restricted browsing contexts
  }
}

purgeLegacyStoredToken();

export interface ApiRequestOptions {
  signal?: AbortSignal;
}

export interface ReqInit extends RequestInit {
  skipUnauthorizedHandler?: boolean;
}

export class ApiError extends Error {
  readonly status: number;
  readonly body?: unknown;

  constructor(message: string, status: number, body?: unknown) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.body = body;
  }
}

export function isAbortError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false;
  return (err as { name?: string }).name === 'AbortError';
}

export function isUnauthorizedError(err: unknown): boolean {
  if (!err || typeof err !== 'object') return false;
  if (err instanceof ApiError) return err.status === 401;
  const record = err as { status?: unknown; message?: unknown };
  return record.status === 401 || record.message === 'UNAUTHORIZED';
}

const unauthorizedListeners = new Set<() => void>();
let unauthorizedNotified = false;

export function subscribeUnauthorized(listener: () => void): () => void {
  unauthorizedListeners.add(listener);
  return () => {
    unauthorizedListeners.delete(listener);
  };
}

function notifyUnauthorized(): void {
  if (unauthorizedNotified) return;
  unauthorizedNotified = true;
  queueMicrotask(() => {
    unauthorizedNotified = false;
  });
  for (const listener of Array.from(unauthorizedListeners)) {
    try {
      listener();
    } catch {
      // Isolate listener errors so req() still rejects with ApiError(401)
    }
  }
}

function summarizeNonJsonBody(text: string): string {
  const titleMatch = text.match(/<title[^>]*>([^<]+)<\/title>/i);
  const raw = titleMatch ? titleMatch[1] : text.replace(/<[^>]+>/g, ' ');
  const compact = raw.replace(/\s+/g, ' ').trim();
  if (!compact) return '';
  return compact.length > 160 ? `${compact.slice(0, 160)}...` : compact;
}

function isIdempotentMethod(method?: string): boolean {
  const m = (method || 'GET').trim().toUpperCase();
  return m === 'GET' || m === 'HEAD';
}

function makeAbortError(signal?: AbortSignal | null): Error {
  if (signal?.reason instanceof Error) {
    return signal.reason;
  }
  const err = new Error('The operation was aborted.');
  err.name = 'AbortError';
  return err;
}

function waitAbortable(ms: number, signal?: AbortSignal | null): Promise<void> {
  if (!signal) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }
  if (signal.aborted) {
    return Promise.reject(makeAbortError(signal));
  }
  return new Promise((resolve, reject) => {
    const onAbort = () => {
      clearTimeout(timer);
      reject(makeAbortError(signal));
    };
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    signal.addEventListener('abort', onAbort, { once: true });
  });
}

async function fetchWithTransientRetry(path: string, init: RequestInit): Promise<Response> {
  const canRetry = isIdempotentMethod(init.method);
  try {
    return await fetch(path, init);
  } catch (err) {
    if (init.signal?.aborted) {
      throw makeAbortError(init.signal);
    }
    if (canRetry && err instanceof TypeError && !isAbortError(err)) {
      await waitAbortable(350, init.signal);
      if (init.signal?.aborted) {
        throw makeAbortError(init.signal);
      }
      return fetch(path, init);
    }
    throw err;
  }
}

export async function req<T>(path: string, init?: ReqInit): Promise<T> {
  const { skipUnauthorizedHandler, ...fetchInit } = init ?? {};
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...(fetchInit.headers as Record<string, string>),
  };
  const res = await fetchWithTransientRetry(path, {
    cache: 'no-store',
    credentials: 'same-origin',
    ...fetchInit,
    headers,
  });
  if (res.status === 401) {
    if (!skipUnauthorizedHandler) {
      notifyUnauthorized();
    }
    throw new ApiError('UNAUTHORIZED', 401);
  }
  const text = await res.text();
  let data: unknown = {};
  let parsedJson = false;
  if (text) {
    try {
      data = JSON.parse(text);
      parsedJson = true;
    } catch {
      parsedJson = false;
    }
  }
  if (!res.ok) {
    let message = '';
    if (parsedJson && data && typeof data === 'object') {
      const record = data as Record<string, unknown>;
      if (typeof record.error === 'string' && record.error.trim()) {
        message = record.error.trim();
      } else if (typeof record.message === 'string' && record.message.trim()) {
        message = record.message.trim();
      }
    }
    if (!message) {
      const snippet = summarizeNonJsonBody(text);
      const statusLabel = res.statusText
        ? `HTTP ${res.status} ${res.statusText}`
        : `HTTP ${res.status}`;
      message =
        snippet && !snippet.toLowerCase().includes(String(res.status))
          ? `${statusLabel}: ${snippet}`
          : snippet || statusLabel;
    }
    throw new ApiError(message, res.status, parsedJson ? data : text);
  }
  if (text && !parsedJson) {
    const snippet = summarizeNonJsonBody(text);
    throw new ApiError(
      snippet
        ? `服务器返回了非 JSON 响应 (HTTP ${res.status}): ${snippet}`
        : `服务器返回了非 JSON 响应 (HTTP ${res.status})`,
      res.status,
      text
    );
  }
  handleServerBuildHeader(res.headers?.get?.('x-strmflow-build'));
  return data as T;
}
