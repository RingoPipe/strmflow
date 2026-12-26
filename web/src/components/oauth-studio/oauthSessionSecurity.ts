import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';

const SENSITIVE_CALLBACK_PARAMS = new Set([
  'code',
  'access_token',
  'refresh_token',
  'id_token',
  'client_secret',
]);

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

export function sanitizeOAuthState(state: string): string {
  return stripControlChars(state).trim();
}

function parseSafeUrl(raw: string, allowedProtocols: ReadonlySet<string>): string {
  const trimmed = stripControlChars(raw).trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(trimmed);
    if (!allowedProtocols.has(parsed.protocol)) return '';
    if (parsed.username || parsed.password) return '';
    return trimmed;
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

export function maskSensitiveCallbackUrl(input: string): string {
  const trimmed = input.trim();
  if (!trimmed) return '';
  try {
    const parsed = new URL(trimmed);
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
