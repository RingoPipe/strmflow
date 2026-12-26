import { describe, expect, it } from 'vitest';
import type { AddOAuthSessionState } from '../accounts/modals/add-account/types';
import type { EditReauthSessionState } from '../accounts/modals/edit-account/editAccountTypes';
import {
  maskSensitiveCallbackUrl,
  sanitizeAddOAuthSession,
  sanitizeEditReauthSession,
  sanitizeOAuthAuthUrl,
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
  });
});
