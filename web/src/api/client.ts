const LEGACY_TOKEN_KEY = 'strmflow_token';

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

function summarizeNonJsonBody(text: string): string {
  const titleMatch = text.match(/<title[^>]*>([^<]+)<\/title>/i);
  const raw = titleMatch ? titleMatch[1] : text.replace(/<[^>]+>/g, ' ');
  const compact = raw.replace(/\s+/g, ' ').trim();
  if (!compact) return '';
  return compact.length > 160 ? `${compact.slice(0, 160)}...` : compact;
}

export async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
    ...(init?.headers as Record<string, string>),
  };
  const res = await fetch(path, {
    cache: 'no-store',
    credentials: 'same-origin',
    ...init,
    headers,
  });
  if (res.status === 401) {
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
  return data as T;
}
