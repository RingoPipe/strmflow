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

export function makeAbortError(signal?: AbortSignal | null): Error {
  if (signal?.reason instanceof Error) {
    return signal.reason;
  }
  const err = new Error('The operation was aborted.');
  err.name = 'AbortError';
  return err;
}

export function summarizeNonJsonBody(text: string): string {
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
