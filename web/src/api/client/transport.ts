import { notifyUnauthorized } from './authEvents';
import {
  ApiError,
  buildHttpError,
  buildNonJsonOkError,
  isAbortError,
  makeAbortError,
  makeTimeoutError,
  parseResponseBody,
} from './errors';
import { handleServerBuildHeader } from './serverBuild';

export interface ApiRequestOptions {
  signal?: AbortSignal;
  timeoutMs?: number;
}

export interface ReqInit extends RequestInit {
  skipUnauthorizedHandler?: boolean;
  timeoutMs?: number;
}

export function pickRequestOptions(
  opts?: ApiRequestOptions
): Pick<ReqInit, 'signal' | 'timeoutMs'> {
  const result: Pick<ReqInit, 'signal' | 'timeoutMs'> = {};
  if (opts?.signal !== undefined) {
    result.signal = opts.signal;
  }
  if (opts?.timeoutMs !== undefined) {
    result.timeoutMs = opts.timeoutMs;
  }
  return result;
}

function isIdempotentMethod(method?: string): boolean {
  const m = (method || 'GET').trim().toUpperCase();
  return m === 'GET' || m === 'HEAD';
}

function createRequestSignal(
  callerSignal?: AbortSignal | null,
  timeoutMs?: number
): {
  signal?: AbortSignal;
  didTimeout: () => boolean;
  cleanup: () => void;
} {
  const hasTimeout = typeof timeoutMs === 'number' && Number.isFinite(timeoutMs) && timeoutMs > 0;
  if (!hasTimeout) {
    return {
      signal: callerSignal ?? undefined,
      didTimeout: () => false,
      cleanup: () => undefined,
    };
  }

  const controller = new AbortController();
  let timedOut = false;

  const onCallerAbort = () => {
    controller.abort(callerSignal?.reason);
  };

  if (callerSignal?.aborted) {
    controller.abort(callerSignal.reason);
    return {
      signal: controller.signal,
      didTimeout: () => false,
      cleanup: () => undefined,
    };
  }

  if (callerSignal) {
    callerSignal.addEventListener('abort', onCallerAbort, { once: true });
  }

  const timer = setTimeout(() => {
    timedOut = true;
    controller.abort(makeTimeoutError(timeoutMs));
  }, timeoutMs);

  return {
    signal: controller.signal,
    didTimeout: () => timedOut,
    cleanup: () => {
      clearTimeout(timer);
      if (callerSignal) {
        callerSignal.removeEventListener('abort', onCallerAbort);
      }
    },
  };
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

async function fetchWithTransientRetry(
  path: string,
  init: RequestInit,
  didTimeout: () => boolean,
  timeoutMs?: number
): Promise<Response> {
  const canRetry = isIdempotentMethod(init.method);
  try {
    return await fetch(path, init);
  } catch (err) {
    if (didTimeout() && typeof timeoutMs === 'number') {
      throw makeTimeoutError(timeoutMs);
    }
    if (init.signal?.aborted) {
      throw makeAbortError(init.signal);
    }
    if (canRetry && err instanceof TypeError && !isAbortError(err)) {
      await waitAbortable(350, init.signal);
      if (didTimeout() && typeof timeoutMs === 'number') {
        throw makeTimeoutError(timeoutMs);
      }
      if (init.signal?.aborted) {
        throw makeAbortError(init.signal);
      }
      try {
        return await fetch(path, init);
      } catch (retryErr) {
        if (didTimeout() && typeof timeoutMs === 'number') {
          throw makeTimeoutError(timeoutMs);
        }
        if (init.signal?.aborted) {
          throw makeAbortError(init.signal);
        }
        throw retryErr;
      }
    }
    throw err;
  }
}

function mergeRequestHeaders(input?: HeadersInit, body?: BodyInit | null): Record<string, string> {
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
  const isFormData = typeof FormData !== 'undefined' && body instanceof FormData;
  if (!hasContentType && !isFormData) {
    headers['Content-Type'] = 'application/json';
  }
  return headers;
}

export async function req<T>(path: string, init?: ReqInit): Promise<T> {
  const { skipUnauthorizedHandler, timeoutMs, signal: callerSignal, ...fetchInit } = init ?? {};
  const headers = mergeRequestHeaders(fetchInit.headers, fetchInit.body);
  const { signal, didTimeout, cleanup } = createRequestSignal(callerSignal, timeoutMs);
  try {
    const res = await fetchWithTransientRetry(
      path,
      {
        cache: 'no-store',
        credentials: 'same-origin',
        ...fetchInit,
        ...(signal ? { signal } : {}),
        headers,
      },
      didTimeout,
      timeoutMs
    );
    if (res.status === 401) {
      if (!skipUnauthorizedHandler) {
        notifyUnauthorized();
      }
      if (typeof res.text === 'function') {
        try {
          await res.text();
        } catch {
          // Ignore body read errors while draining an unauthorized response.
        }
      }
      throw new ApiError('UNAUTHORIZED', 401);
    }
    if (res.status === 204 || res.status === 205) {
      handleServerBuildHeader(res.headers?.get?.('x-strmflow-build'));
      return {} as T;
    }
    let text: string;
    try {
      text = await res.text();
    } catch (err) {
      if (didTimeout() && typeof timeoutMs === 'number') {
        throw makeTimeoutError(timeoutMs);
      }
      if (signal?.aborted) {
        throw makeAbortError(signal);
      }
      throw err;
    }
    const { data, parsedJson } = parseResponseBody(text);
    if (!res.ok) {
      throw buildHttpError(res, text, data, parsedJson);
    }
    if (text && !parsedJson) {
      throw buildNonJsonOkError(res, text);
    }
    handleServerBuildHeader(res.headers?.get?.('x-strmflow-build'));
    return data as T;
  } finally {
    cleanup();
  }
}
