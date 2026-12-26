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

export function buildHttpError(
  res: Response,
  text: string,
  data: unknown,
  parsedJson: boolean
): ApiError {
  let message = '';
  if (parsedJson && isRecord(data)) {
    if (typeof data.error === 'string' && data.error.trim()) {
      message = data.error.trim();
    } else if (typeof data.message === 'string' && data.message.trim()) {
      message = data.message.trim();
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
  return new ApiError(message, res.status, parsedJson ? data : text);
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
