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

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

export function isAbortError(err: unknown): boolean {
  if (!isRecord(err)) return false;
  return err.name === 'AbortError';
}

export function isTimeoutError(err: unknown): boolean {
  if (!isRecord(err)) return false;
  if (err instanceof ApiError) {
    return err.status === 408 && err.body === 'TIMEOUT';
  }
  return err.name === 'TimeoutError';
}

export function isUnauthorizedError(err: unknown): boolean {
  if (!isRecord(err)) return false;
  if (err instanceof ApiError) return err.status === 401;
  return err.status === 401 || err.message === 'UNAUTHORIZED';
}

export function makeAbortError(signal?: AbortSignal | null): Error {
  if (signal?.reason instanceof Error) {
    return signal.reason;
  }
  const err = new Error('The operation was aborted.');
  err.name = 'AbortError';
  return err;
}

export function makeTimeoutError(timeoutMs: number): ApiError {
  return new ApiError(`请求超时（>${Math.max(1, Math.round(timeoutMs))}ms）`, 408, 'TIMEOUT');
}

function summarizeNonJsonBody(text: string): string {
  const titleMatch = text.match(/<title[^>]*>([^<]+)<\/title>/i);
  const raw = titleMatch ? titleMatch[1] : text.replace(/<[^>]+>/g, ' ');
  const compact = raw.replace(/\s+/g, ' ').trim();
  if (!compact) return '';
  return compact.length > 160 ? `${compact.slice(0, 160)}...` : compact;
}

export function parseResponseBody(text: string): { data: unknown; parsedJson: boolean } {
  if (!text) {
    return { data: {}, parsedJson: false };
  }
  try {
    return { data: JSON.parse(text), parsedJson: true };
  } catch {
    return { data: {}, parsedJson: false };
  }
}

const SENSITIVE_KEY_PATTERN =
  /^(?:.*[_-])?(?:password|passwd|secret|token|api_?key|private_?key|authorization|cookie|set-cookie|credential)s?$/i;
const MAX_SANITIZE_DEPTH = 8;

function sanitizeErrorBody(value: unknown, depth = 0, seen = new WeakSet<object>()): unknown {
  if (value === null || typeof value !== 'object') {
    return value;
  }
  if (depth >= MAX_SANITIZE_DEPTH || seen.has(value)) {
    return '[TRUNCATED]';
  }
  seen.add(value);
  if (Array.isArray(value)) {
    return value.map((item) => sanitizeErrorBody(item, depth + 1, seen));
  }
  const sanitized: Record<string, unknown> = {};
  for (const [key, entry] of Object.entries(value)) {
    if (SENSITIVE_KEY_PATTERN.test(key)) {
      sanitized[key] = '[REDACTED]';
    } else {
      sanitized[key] = sanitizeErrorBody(entry, depth + 1, seen);
    }
  }
  return sanitized;
}

function extractStructuredErrorMessage(data: unknown): string {
  if (typeof data === 'string' && data.trim()) {
    return data.trim();
  }
  if (!isRecord(data)) {
    return '';
  }
  if (typeof data.error === 'string' && data.error.trim()) {
    return data.error.trim();
  }
  if (isRecord(data.error) && typeof data.error.message === 'string' && data.error.message.trim()) {
    return data.error.message.trim();
  }
  if (typeof data.message === 'string' && data.message.trim()) {
    return data.message.trim();
  }
  if (typeof data.detail === 'string' && data.detail.trim()) {
    return data.detail.trim();
  }
  return '';
}

export function buildHttpError(
  res: Response,
  text: string,
  data: unknown,
  parsedJson: boolean
): ApiError {
  const statusLabel = res.statusText
    ? `HTTP ${res.status} ${res.statusText}`
    : `HTTP ${res.status}`;
  let message = parsedJson ? extractStructuredErrorMessage(data) : '';
  if (!message) {
    if (parsedJson) {
      message = statusLabel;
    } else {
      const snippet = summarizeNonJsonBody(text);
      message =
        snippet && !snippet.toLowerCase().includes(String(res.status))
          ? `${statusLabel}: ${snippet}`
          : snippet || statusLabel;
    }
  }
  return new ApiError(message, res.status, parsedJson ? sanitizeErrorBody(data) : text);
}

export function buildNonJsonOkError(res: Response, text: string): ApiError {
  const snippet = summarizeNonJsonBody(text);
  return new ApiError(
    snippet
      ? `服务器返回了非 JSON 响应 (HTTP ${res.status}): ${snippet}`
      : `服务器返回了非 JSON 响应 (HTTP ${res.status})`,
    res.status,
    text
  );
}
