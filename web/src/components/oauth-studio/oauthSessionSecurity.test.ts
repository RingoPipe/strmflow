import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import {
  maskSensitiveCallbackUrl,
  redactSensitiveErrorText,
  sanitizeAddOAuthSession,
  sanitizeEditReauthSession,
  sanitizeOAuthAuthUrl,
  sanitizeOAuthConfigForModal,
  sanitizeOAuthRedirectUri,
  sanitizeOAuthState,
} from './oauthSessionSecurity';

describe('oauthSessionSecurity', () => {
  it('sanitizes OAuth state by trimming and stripping control characters', () => {
    expect(sanitizeOAuthState('  state-abc-123  ')).toBe('state-abc-123');
    expect(sanitizeOAuthState('state\r\n\t\x00\x7f-ok')).toBe('state-ok');
    expect(sanitizeOAuthState('   \n\t  ')).toBe('');
  });

  it('allows only https auth URLs without embedded credentials', () => {
    expect(sanitizeOAuthAuthUrl('https://accounts.google.com/o/oauth2/v2/auth?scope=drive')).toBe(
      'https://accounts.google.com/o/oauth2/v2/auth?scope=drive'
    );
    expect(sanitizeOAuthAuthUrl('  https://accounts.google.com/auth  ')).toBe(
      'https://accounts.google.com/auth'
    );
    expect(sanitizeOAuthAuthUrl('http://accounts.google.com/auth')).toBe('');
    expect(sanitizeOAuthAuthUrl('javascript:alert(1)')).toBe('');
    expect(sanitizeOAuthAuthUrl('data:text/html,<script>alert(1)</script>')).toBe('');
    expect(sanitizeOAuthAuthUrl('https://user:pass@accounts.google.com/auth')).toBe('');
    expect(sanitizeOAuthAuthUrl('not-a-url')).toBe('');
    expect(sanitizeOAuthAuthUrl('')).toBe('');
  });

  it('allows http and https redirect URIs while rejecting dangerous schemes and credentials', () => {
    expect(sanitizeOAuthRedirectUri('http://127.0.0.1:53682/')).toBe('http://127.0.0.1:53682/');
    expect(sanitizeOAuthRedirectUri('http://localhost:8686/api/oauth/callback')).toBe(
      'http://localhost:8686/api/oauth/callback'
    );
    expect(sanitizeOAuthRedirectUri('https://strmflow.example.com/api/oauth/callback')).toBe(
      'https://strmflow.example.com/api/oauth/callback'
    );
    expect(sanitizeOAuthRedirectUri('javascript:alert(1)')).toBe('');
    expect(sanitizeOAuthRedirectUri('vbscript:msgbox(1)')).toBe('');
    expect(sanitizeOAuthRedirectUri('data:text/plain,callback')).toBe('');
    expect(sanitizeOAuthRedirectUri('file:///etc/passwd')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://admin:secret@strmflow.example.com/cb')).toBe('');
    expect(sanitizeOAuthRedirectUri('   ')).toBe('');
  });

  it('fails closed on control chars, internal whitespace, and malformed authorities, and returns canonical href', () => {
    expect(sanitizeOAuthRedirectUri('https://example.com/cb\r\nfoo')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://example.com/cb\x00')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://example.com/cb\x7f')).toBe('');
    expect(sanitizeOAuthRedirectUri('\nhttps://example.com/cb')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://example.com/a b')).toBe('');
    expect(sanitizeOAuthRedirectUri('https:///evil.com')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://\\evil.com')).toBe('');
    expect(sanitizeOAuthRedirectUri('https:\\\\evil.com')).toBe('');
    expect(sanitizeOAuthRedirectUri('https:/evil.com')).toBe('');
    expect(sanitizeOAuthRedirectUri('https://')).toBe('');

    expect(sanitizeOAuthAuthUrl('https://accounts.google.com/auth\r\nX-Injected: 1')).toBe('');
    expect(sanitizeOAuthAuthUrl('https://accounts.google.com/auth path')).toBe('');
    expect(sanitizeOAuthAuthUrl('https:///evil.com/auth')).toBe('');
    expect(sanitizeOAuthAuthUrl('https://\\evil.com/auth')).toBe('');

    expect(sanitizeOAuthRedirectUri('HTTPS://Example.COM:443/api/oauth/callback')).toBe(
      'https://example.com/api/oauth/callback'
    );
    expect(sanitizeOAuthAuthUrl('HTTPS://Accounts.Google.COM')).toBe(
      'https://accounts.google.com/'
    );
  });

  it('sanitizes lifted AddOAuthSessionState and EditReauthSessionState objects', () => {
    const addSession: AddOAuthSessionState = {
      account_remark: 'Studio',
      reuse_account_id: '',
      redirect_uri: 'javascript:alert(1)',
      scope_mode: 'readonly',
      perms: { driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false },
      oauthState: '  state-1\r\n ',
      callbackUrlInput: 'http://localhost:8686/cb?code=abc',
    };
    expect(sanitizeAddOAuthSession(addSession)).toEqual({
      ...addSession,
      redirect_uri: '',
      oauthState: 'state-1',
    });

    const editSession: EditReauthSessionState = {
      accountId: 'acc-1',
      driveScope: 'readwrite',
      gcpSaBuilder: false,
      orgGroupAdmin: false,
      reauthRedirectUri: 'data:text/html,evil',
      reauthUrl: 'http://insecure.example.com/auth',
      reauthState: '\tstate-2\n',
      reauthCallbackInput: '',
      showAdvancedReauth: false,
    };
    expect(sanitizeEditReauthSession(editSession)).toEqual({
      ...editSession,
      reauthRedirectUri: '',
      reauthUrl: '',
      reauthState: 'state-2',
    });
  });

  it('masks sensitive tokens and auth codes in callback URLs', () => {
    expect(maskSensitiveCallbackUrl('')).toBe('');
    expect(maskSensitiveCallbackUrl('raw-auth-code-secret')).toBe('***');

    const maskedQuery = maskSensitiveCallbackUrl(
      'http://localhost:8686/api/oauth/callback?code=4/secret-code&state=ok-state&scope=drive'
    );
    expect(maskedQuery).toContain('code=***');
    expect(maskedQuery).toContain('state=ok-state');
    expect(maskedQuery).not.toContain('secret-code');

    const maskedHash = maskSensitiveCallbackUrl(
      'https://example.com/cb#access_token=tok123&refresh_token=ref456&state=s1'
    );
    expect(maskedHash).toContain('access_token=***');
    expect(maskedHash).toContain('refresh_token=***');
    expect(maskedHash).toContain('state=s1');
    expect(maskedHash).not.toContain('tok123');
    expect(maskedHash).not.toContain('ref456');

    const maskedCreds = maskSensitiveCallbackUrl(
      'https://admin:supersecret@example.com/cb?api_key=k123&token=t456'
    );
    expect(maskedCreds).not.toContain('admin');
    expect(maskedCreds).not.toContain('supersecret');
    expect(maskedCreds).not.toContain('k123');
    expect(maskedCreds).not.toContain('t456');
    expect(maskedCreds).toContain('api_key=***');
    expect(maskedCreds).toContain('token=***');
  });

  it('redacts OAuth tokens, client secrets, private keys, and sensitive callback URLs from error text', () => {
    expect(redactSensitiveErrorText('')).toBe('');
    expect(redactSensitiveErrorText('quota exceeded')).toBe('quota exceeded');
    expect(redactSensitiveErrorText('docs at https://developers.google.com/drive/api')).toBe(
      'docs at https://developers.google.com/drive/api'
    );

    const rawError = [
      'Failed request https://user:pass@localhost:8686/cb?code=4/abc&state=st1',
      'Authorization: Bearer secret-bearer-token-99',
      'tokens: ya29.access-token-1 1//refresh-token-2 GOCSPX-client-secret-3',
      '{"client_secret":"json-secret","refresh_token":"json-refresh"}',
      'private_key=inline-key',
      '-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcw\n-----END PRIVATE KEY-----',
    ].join(' | ');

    const redacted = redactSensitiveErrorText(rawError);
    expect(redacted).not.toContain('user:pass');
    expect(redacted).not.toContain('4/abc');
    expect(redacted).not.toContain('secret-bearer-token-99');
    expect(redacted).not.toContain('ya29.access-token-1');
    expect(redacted).not.toContain('1//refresh-token-2');
    expect(redacted).not.toContain('GOCSPX-client-secret-3');
    expect(redacted).not.toContain('json-secret');
    expect(redacted).not.toContain('json-refresh');
    expect(redacted).not.toContain('inline-key');
    expect(redacted).not.toContain('MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcw');
    expect(redacted).toContain('code=***');
    expect(redacted).toContain('Bearer ***');
    expect(redacted).toContain('[REDACTED_PRIVATE_KEY]');
  });

  it('sanitizes server and oauth_draft redirect URIs in config for modals', () => {
    const unsafeConfig = makeConfig({
      server: {
        ...makeConfig().server,
        oauth_redirect_uri: 'javascript:alert(1)',
      },
      oauth_draft: {
        account_remark: 'Studio',
        client_id: 'cid',
        client_secret: '',
        redirect_uri: 'data:text/html,<script>alert(1)</script>',
        scope_mode: 'readonly',
      },
    });

    const sanitized = sanitizeOAuthConfigForModal(unsafeConfig);
    expect(sanitized.server.oauth_redirect_uri).toBe('');
    expect(sanitized.oauth_draft?.redirect_uri).toBe('');

    const safeConfig = makeConfig({
      server: {
        ...makeConfig().server,
        oauth_redirect_uri: 'https://strmflow.example.com/api/oauth/callback',
      },
      oauth_draft: undefined,
    });
    const sanitizedSafe = sanitizeOAuthConfigForModal(safeConfig);
    expect(sanitizedSafe.server.oauth_redirect_uri).toBe(
      'https://strmflow.example.com/api/oauth/callback'
    );
    expect(sanitizedSafe.oauth_draft).toBeUndefined();
  });
});
