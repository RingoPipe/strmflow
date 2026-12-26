import type {
  TelegramStudioScenarioPreview,
  TelegramTemplateDiagnostic,
  TelegramTemplateValidationResult,
} from '../../api/integrations';
import type { OutboundWebhookConfig } from '../../types/config';
import type { NotifyChannelDraft } from './notifyPanelHelpers';

const HEADER_TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const SENSITIVE_HEADER_RE =
  /(?:authorization|cookie|token|secret|key|password|passwd|credential|auth)/i;
const SAFE_TELEGRAM_BUTTON_SCHEME_RE = /^(?:https?:\/\/|tg:\/\/)/i;
const TEMPLATE_TOKEN_PREFIX_RE = /^\{\{[a-zA-Z0-9_.-]+\}\}/;

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) return true;
  }
  return false;
}

function hasHeaderUnsafeChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i);
    if (code === 0x00 || code === 0x0a || code === 0x0d) return true;
  }
  return false;
}

export function isRedactedSecretSentinel(value: string | undefined): boolean {
  if (typeof value !== 'string') return false;
  return value.trim().toUpperCase() === '[REDACTED]';
}

export function normalizeSecretForSubmit(value: string | undefined, clearFlag?: boolean): string {
  if (clearFlag) return '';
  if (typeof value !== 'string' || !value) return '';
  if (isRedactedSecretSentinel(value)) return '';
  return value;
}

export function isSensitiveHeaderName(name: string): boolean {
  return SENSITIVE_HEADER_RE.test(name.trim());
}

export function sanitizeHeadersForSubmit(
  headers: Record<string, string> | undefined
): Record<string, string> {
  if (!headers || typeof headers !== 'object') return {};
  let changed = false;
  const next: Record<string, string> = {};
  for (const [rawKey, rawVal] of Object.entries(headers)) {
    const key = rawKey.trim();
    if (!key) {
      changed = true;
      continue;
    }
    const strVal = typeof rawVal === 'string' ? rawVal : '';
    const sanitizedVal =
      isSensitiveHeaderName(key) && isRedactedSecretSentinel(strVal) ? '' : strVal;
    if (key !== rawKey || sanitizedVal !== rawVal) {
      changed = true;
    }
    next[key] = sanitizedVal;
  }
  return changed ? next : headers;
}

export function sanitizeChannelDraftForSubmit(draft: NotifyChannelDraft): NotifyChannelDraft {
  const tg = draft.telegram;
  const nextBotToken = normalizeSecretForSubmit(tg.bot_token);
  const nextTmdbKey = normalizeSecretForSubmit(tg.tmdb_api_key, tg.clear_tmdb_api_key);
  const tgChanged =
    (typeof tg.bot_token === 'string' && nextBotToken !== tg.bot_token) ||
    (typeof tg.tmdb_api_key === 'string' && nextTmdbKey !== tg.tmdb_api_key) ||
    (Boolean(tg.clear_tmdb_api_key) && Boolean(tg.tmdb_api_key));

  const wc = draft.wechat;
  const nextAppSecret = normalizeSecretForSubmit(wc.appsecret);
  const nextBotWebhookKey = normalizeSecretForSubmit(wc.bot_webhook_key);
  const wcChanged =
    (typeof wc.appsecret === 'string' && nextAppSecret !== wc.appsecret) ||
    (typeof wc.bot_webhook_key === 'string' && nextBotWebhookKey !== wc.bot_webhook_key);

  const custom = draft.custom_notify;
  const nextHeaders = custom.headers ? sanitizeHeadersForSubmit(custom.headers) : custom.headers;
  const customChanged = nextHeaders !== custom.headers;

  return {
    telegram: tgChanged
      ? {
          ...tg,
          bot_token: nextBotToken,
          tmdb_api_key: nextTmdbKey,
        }
      : tg,
    wechat: wcChanged
      ? {
          ...wc,
          appsecret: nextAppSecret,
          bot_webhook_key: nextBotWebhookKey,
        }
      : wc,
    custom_notify: customChanged
      ? {
          ...custom,
          headers: nextHeaders ?? {},
        }
      : custom,
  };
}

export function sanitizeOutboundWebhookForSubmit(
  item: OutboundWebhookConfig
): OutboundWebhookConfig {
  return {
    ...item,
    secret: normalizeSecretForSubmit(item.secret, item.clear_secret),
    headers: sanitizeHeadersForSubmit(item.headers),
  };
}

export function validateHttpEndpointUrl(
  raw: string | undefined,
  options: { required: boolean; requiredMessage?: string }
): string | undefined {
  const source = raw ?? '';
  if (hasControlChar(source)) {
    return 'URL 不能包含空格或控制字符';
  }
  const trimmed = source.trim();
  if (!trimmed) {
    return options.required ? (options.requiredMessage ?? '请填写 URL') : undefined;
  }
  if (/\s/.test(trimmed)) {
    return 'URL 不能包含空格或控制字符';
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return 'URL 格式无效，请输入完整的 http:// 或 https:// 地址';
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    return '仅支持 http:// 或 https:// 协议的 URL';
  }
  if (!parsed.hostname) {
    return 'URL 缺少有效的主机名';
  }
  return undefined;
}

export function validateCustomHeaders(
  headers: Record<string, string> | undefined
): string | undefined {
  if (!headers || typeof headers !== 'object') return undefined;
  for (const [rawKey, rawVal] of Object.entries(headers)) {
    const key = rawKey.trim();
    if (!key) {
      return '请求头名称不能为空';
    }
    if (!HEADER_TOKEN_RE.test(key)) {
      return `请求头名称「${key}」包含非法字符`;
    }
    if (typeof rawVal === 'string' && hasHeaderUnsafeChar(rawVal)) {
      return `请求头「${key}」的值不能包含换行或控制字符`;
    }
  }
  return undefined;
}

export function validateTemplatePayload(
  raw: string | undefined,
  options: { required?: boolean; requiredMessage?: string } = {}
): string | undefined {
  const text = typeof raw === 'string' ? raw : '';
  if (options.required && !text.trim()) {
    return options.requiredMessage ?? '请填写 Body 模板';
  }
  if (text.includes('\u0000')) {
    return '模板内容不能包含空字节控制字符';
  }
  let idx = 0;
  let depth = 0;
  while (idx < text.length) {
    if (text[idx] === '{' && text[idx + 1] === '{') {
      depth += 1;
      idx += 2;
      continue;
    }
    if (text[idx] === '}' && text[idx + 1] === '}') {
      if (depth === 0) {
        return '模板占位符 {{ }} 未正确闭合';
      }
      depth -= 1;
      idx += 2;
      continue;
    }
    idx += 1;
  }
  if (depth !== 0) {
    return '模板占位符 {{ }} 未正确闭合';
  }
  return undefined;
}

export function isSafeTelegramButtonUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (hasControlChar(trimmed)) return false;
  if (TEMPLATE_TOKEN_PREFIX_RE.test(trimmed)) return true;
  return SAFE_TELEGRAM_BUTTON_SCHEME_RE.test(trimmed);
}

export function extractApiMessage(res: unknown, fallback: string): string {
  if (res && typeof res === 'object' && 'message' in res) {
    const message = (res as { message?: unknown }).message;
    if (typeof message === 'string' && message.trim()) {
      return message;
    }
  }
  return fallback;
}

export function extractWebhookTestResults(
  res: unknown
): { ok: true; message: string } | { ok: false; error: string } {
  if (!res || typeof res !== 'object' || !('results' in res)) {
    return { ok: false, error: '服务端返回了异常的测试响应' };
  }
  const results = (res as { results?: unknown }).results;
  if (!Array.isArray(results)) {
    return { ok: false, error: '服务端返回了异常的测试响应' };
  }
  const lines = results
    .filter((entry): entry is string => typeof entry === 'string')
    .map((entry) => entry.trim())
    .filter(Boolean);
  return {
    ok: true,
    message: lines.length > 0 ? lines.join(' | ') : '模拟推送已完成',
  };
}

function normalizeDiagnostic(raw: unknown): TelegramTemplateDiagnostic | null {
  if (!raw || typeof raw !== 'object') return null;
  const item = raw as Record<string, unknown>;
  if (typeof item.message !== 'string') return null;
  return {
    line: typeof item.line === 'number' && Number.isFinite(item.line) ? item.line : 1,
    column: typeof item.column === 'number' && Number.isFinite(item.column) ? item.column : 1,
    severity: typeof item.severity === 'string' ? item.severity : 'error',
    message: item.message,
    target: typeof item.target === 'string' ? item.target : undefined,
  };
}

function normalizeScenarioPreview(raw: unknown): TelegramStudioScenarioPreview | null {
  if (!raw || typeof raw !== 'object') return null;
  const item = raw as Record<string, unknown>;
  if (typeof item.scenario !== 'string') return null;
  return {
    scenario: item.scenario,
    label: typeof item.label === 'string' ? item.label : item.scenario,
    standard_html: typeof item.standard_html === 'string' ? item.standard_html : '',
    rich_html: typeof item.rich_html === 'string' ? item.rich_html : '',
    has_poster: Boolean(item.has_poster),
    has_buttons: Boolean(item.has_buttons),
  };
}

export function normalizeTelegramValidationResult(
  res: unknown
): TelegramTemplateValidationResult | null {
  if (!res || typeof res !== 'object') return null;
  const obj = res as Record<string, unknown>;
  if (typeof obj.valid !== 'boolean') return null;

  const standardErrors = Array.isArray(obj.standard_errors)
    ? obj.standard_errors
        .map(normalizeDiagnostic)
        .filter((d): d is TelegramTemplateDiagnostic => d !== null)
    : [];
  const richErrors = Array.isArray(obj.rich_errors)
    ? obj.rich_errors
        .map(normalizeDiagnostic)
        .filter((d): d is TelegramTemplateDiagnostic => d !== null)
    : [];
  const warnings = Array.isArray(obj.warnings)
    ? obj.warnings
        .map(normalizeDiagnostic)
        .filter((d): d is TelegramTemplateDiagnostic => d !== null)
    : [];
  const previews = Array.isArray(obj.previews)
    ? obj.previews
        .map(normalizeScenarioPreview)
        .filter((p): p is TelegramStudioScenarioPreview => p !== null)
    : [];

  return {
    valid: obj.valid && standardErrors.length === 0 && richErrors.length === 0,
    standard_errors: standardErrors,
    rich_errors: richErrors,
    warnings,
    previews,
  };
}
