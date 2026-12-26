import { notifyUnauthorized } from './authEvents';
import {
  ApiError,
  buildHttpError,
  buildNonJsonOkError,
  isAbortError,
  makeAbortError,
  parseResponseBody,
} from './errors';
import { handleServerBuildHeader } from './serverBuild';

export interface ApiRequestOptions {
  signal?: AbortSignal;
}

export interface ReqInit extends RequestInit {
  skipUnauthorizedHandler?: boolean;
}

function isIdempotentMethod(method?: string): boolean {
  const m = (method || 'GET').trim().toUpperCase();
  return m === 'GET' || m === 'HEAD';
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

function mergeRequestHeaders(input?: HeadersInit): Record<string, string> {
  const headers: Record<string, string> = {};
  let hasContentType = false;
  const assign = (key: string, value: string) => {
    if (key.toLowerCase() === 'content-type') {
      hasContentType = true;
    }
    headers[key] = value;
  };
  if (input instanceof Headers) {
    input.forEach((value, key) => {
      assign(key, value);
    });
  } else if (Array.isArray(input)) {
    for (const [key, value] of input) {
      assign(key, value);
    }
  } else if (input) {
    for (const [key, value] of Object.entries(input)) {
      if (value !== undefined) {
        assign(key, value);
      }
    }
  }
  if (!hasContentType) {
    headers['Content-Type'] = 'application/json';
  }
  return headers;
}

export async function req<T>(path: string, init?: ReqInit): Promise<T> {
  const { skipUnauthorizedHandler, ...fetchInit } = init ?? {};
  const headers = mergeRequestHeaders(fetchInit.headers);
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
  const { data, parsedJson } = parseResponseBody(text);
  if (!res.ok) {
    throw buildHttpError(res, text, data, parsedJson);
  }
  if (text && !parsedJson) {
    throw buildNonJsonOkError(res, text);
  }
  handleServerBuildHeader(res.headers?.get?.('x-strmflow-build'));
  return data as T;
}
