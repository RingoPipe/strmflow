import type { AppConfig } from '../../types/config';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';

const SENSITIVE_CALLBACK_PARAMS = new Set([
  'code',
  'access_token',
  'refresh_token',
  'id_token',
  'client_secret',
  'token',
  'secret',
  'api_key',
  'key',
  'private_key',
  'authorization',
]);

const PEM_PRIVATE_KEY_RE =
  /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g;
const URL_IN_TEXT_RE = /https?:\/\/[^\s"'<>]+/gi;
const BEARER_TOKEN_RE = /\bBearer\s+[A-Za-z0-9\-._~+/]+=*/gi;
const GOOGLE_SECRET_TOKEN_RE = /\b(?:ya29\.|1\/\/|GOCSPX-)[A-Za-z0-9\-._~+/]+/g;
const JSON_SECRET_FIELD_RE =
  /("(?:client_secret|refresh_token|access_token|id_token|private_key)"\s*:\s*")([^"]*)(")/gi;
const KV_SECRET_FIELD_RE =
  /(\b(?:client_secret|refresh_token|access_token|id_token|private_key)\s*[=:]\s*)([^\s,&;'"]+)/gi;

function stripControlChars(value: string): string {
  let out = '';
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    if (code >= 0x20 && code !== 0x7f) {
      out += value[i];
    }
  }
  return out;
}

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) {
      return true;
    }
  }
  return false;
}

export function sanitizeOAuthState(state: string): string {
  return stripControlChars(state).trim();
}

function parseSafeUrl(raw: string, allowedProtocols: ReadonlySet<string>): string {
  if (hasControlChar(raw)) return '';
  const trimmed = raw.trim();
  if (!trimmed || /\s/.test(trimmed) || !/^https?:\/\/[^/\\]/i.test(trimmed)) return '';
  try {
    const parsed = new URL(trimmed);
    if (!allowedProtocols.has(parsed.protocol)) return '';
    if (!parsed.hostname || parsed.username || parsed.password) return '';
    return parsed.href;
  } catch {
    return '';
  }
}

const HTTPS_ONLY = new Set(['https:']);
const HTTP_OR_HTTPS = new Set(['https:', 'http:']);

export function sanitizeOAuthAuthUrl(url: string): string {
  return parseSafeUrl(url, HTTPS_ONLY);
}

export function sanitizeOAuthRedirectUri(uri: string): string {
  return parseSafeUrl(uri, HTTP_OR_HTTPS);
}

export function sanitizeAddOAuthSession(session: AddOAuthSessionState): AddOAuthSessionState {
  return {
    ...session,
    redirect_uri: sanitizeOAuthRedirectUri(session.redirect_uri),
    oauthState: sanitizeOAuthState(session.oauthState),
  };
}

export function sanitizeEditReauthSession(session: EditReauthSessionState): EditReauthSessionState {
  return {
    ...session,
    reauthRedirectUri: sanitizeOAuthRedirectUri(session.reauthRedirectUri),
    reauthUrl: sanitizeOAuthAuthUrl(session.reauthUrl),
    reauthState: sanitizeOAuthState(session.reauthState),
  };
}

export function sanitizeOAuthConfigForModal(config: AppConfig): AppConfig {
  const safeRedirectUri = sanitizeOAuthRedirectUri(config.server.oauth_redirect_uri ?? '');
  const safeDraft = config.oauth_draft
    ? {
        ...config.oauth_draft,
        redirect_uri: sanitizeOAuthRedirectUri(config.oauth_draft.redirect_uri ?? ''),
      }
    : config.oauth_draft;

  return {
    ...config,
    server: {
      ...config.server,
      oauth_redirect_uri: safeRedirectUri,
    },
    oauth_draft: safeDraft,
  };
}

export function maskSensitiveCallbackUrl(input: string): string {
  const trimmed = input.trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(trimmed);
    if (parsed.username || parsed.password) {
      parsed.username = '';
      parsed.password = '';
    }
    for (const key of Array.from(parsed.searchParams.keys())) {
      if (SENSITIVE_CALLBACK_PARAMS.has(key.toLowerCase())) {
        parsed.searchParams.set(key, '***');
      }
    }
    if (parsed.hash && parsed.hash.length > 1) {
      const hashParams = new URLSearchParams(parsed.hash.slice(1));
      let hashChanged = false;
      for (const key of Array.from(hashParams.keys())) {
        if (SENSITIVE_CALLBACK_PARAMS.has(key.toLowerCase())) {
          hashParams.set(key, '***');
          hashChanged = true;
        }
      }
      if (hashChanged) {
        parsed.hash = `#${hashParams.toString()}`;
      }
    }
    return parsed.toString();
  } catch {
    return '***';
  }
}

export function redactSensitiveErrorText(message: string): string {
  if (!message) return '';
  return message
    .replace(PEM_PRIVATE_KEY_RE, '[REDACTED_PRIVATE_KEY]')
    .replace(URL_IN_TEXT_RE, (match) => {
      try {
        const parsed = new URL(match);
        const hasCreds = Boolean(parsed.username || parsed.password);
        const hasSensitiveQuery = Array.from(parsed.searchParams.keys()).some((k) =>
          SENSITIVE_CALLBACK_PARAMS.has(k.toLowerCase())
        );
        const hasSensitiveHash =
          parsed.hash.length > 1 &&
          Array.from(new URLSearchParams(parsed.hash.slice(1)).keys()).some((k) =>
            SENSITIVE_CALLBACK_PARAMS.has(k.toLowerCase())
          );
        return hasCreds || hasSensitiveQuery || hasSensitiveHash
          ? maskSensitiveCallbackUrl(match)
          : match;
      } catch {
        return match;
      }
    })
    .replace(BEARER_TOKEN_RE, 'Bearer ***')
    .replace(GOOGLE_SECRET_TOKEN_RE, '***')
    .replace(JSON_SECRET_FIELD_RE, '$1***$3')
    .replace(KV_SECRET_FIELD_RE, '$1***');
}
