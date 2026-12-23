import { describe, expect, it } from 'vitest';
import { makeAccount, makeConfig } from '../../../../../test/fixtures';
import {
  buildLiftedOAuthSession,
  createInitialOAuthBaseline,
  getClearedOAuthErrorFields,
  isOAuthDraftDirty,
  restoreDraftFromSession,
  shouldInvalidateOAuthState,
  validateExchangeCodeFields,
  validateOpenOAuthFields,
} from './sessionState';

describe('add-account-oauth/sessionState', () => {
  it('creates initial OAuth baseline from config, accounts, and initialScopeMode', () => {
    const config = makeConfig({
      oauth_draft: {
        account_remark: 'Saved Remark',
        reuse_account_id: '',
        client_id: 'saved-cid',
        client_secret: 'saved-sec',
        redirect_uri: 'https://saved.example.com/callback',
        scope_mode: 'readwrite',
      },
    });
    const oauthAccounts = [makeAccount({ id: 'oauth-1', auth_type: 'oauth' })];

    const baseline = createInitialOAuthBaseline(
      config,
      oauthAccounts,
      'gcp_sa_builder',
      'https://app.example.com'
    );

    expect(baseline.draft.account_remark).toBe('GCP SA 建号账号');
    expect(baseline.draft.reuse_account_id).toBe('oauth-1');
    expect(baseline.draft.scope_mode).toBe('gcp_sa_builder');
    expect(baseline.perms).toEqual({
      driveScope: 'none',
      gcpSaBuilder: true,
      orgGroupAdmin: false,
    });
  });

  it('restores draft fields from lifted oauthSession when present', () => {
    const baseline = createInitialOAuthBaseline(
      makeConfig(),
      [],
      undefined,
      'https://app.example.com'
    );

    expect(restoreDraftFromSession(baseline.draft, null)).toBe(baseline.draft);

    const restored = restoreDraftFromSession(baseline.draft, {
      account_remark: 'Restored',
      reuse_account_id: 'acc-9',
      redirect_uri: 'http://127.0.0.1:53682/',
      scope_mode: 'readwrite',
      perms: { driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: false },
      oauthState: 'state-1',
      callbackUrlInput: 'code-1',
    });

    expect(restored).toEqual({
      ...baseline.draft,
      account_remark: 'Restored',
      reuse_account_id: 'acc-9',
      redirect_uri: 'http://127.0.0.1:53682/',
      scope_mode: 'readwrite',
    });
  });

  it('builds lifted OAuth session with fallback empty reuse_account_id', () => {
    const baseline = createInitialOAuthBaseline(
      makeConfig(),
      [],
      undefined,
      'https://app.example.com'
    );
    const session = buildLiftedOAuthSession(
      { ...baseline.draft, reuse_account_id: undefined },
      baseline.perms,
      'st-123',
      'cb-url'
    );

    expect(session).toEqual({
      account_remark: baseline.draft.account_remark,
      reuse_account_id: '',
      redirect_uri: baseline.draft.redirect_uri,
      scope_mode: baseline.draft.scope_mode,
      perms: baseline.perms,
      oauthState: 'st-123',
      callbackUrlInput: 'cb-url',
    });
  });

  it('tracks dirty state while ignoring lifted active draft edits unless credentials changed', () => {
    const baseline = createInitialOAuthBaseline(
      makeConfig(),
      [],
      undefined,
      'https://app.example.com'
    );

    expect(
      isOAuthDraftDirty({
        draft: baseline.draft,
        addPerms: baseline.perms,
        callbackUrlInput: '   ',
        oauthState: '',
        baseline,
        hasSessionListener: false,
      })
    ).toBe(false);

    expect(
      isOAuthDraftDirty({
        draft: { ...baseline.draft, account_remark: 'Edited' },
        addPerms: baseline.perms,
        callbackUrlInput: '',
        oauthState: 'active-state',
        baseline,
        hasSessionListener: true,
      })
    ).toBe(false);

    expect(
      isOAuthDraftDirty({
        draft: { ...baseline.draft, client_id: 'new-cid' },
        addPerms: baseline.perms,
        callbackUrlInput: '',
        oauthState: 'active-state',
        baseline,
        hasSessionListener: true,
      })
    ).toBe(true);

    expect(
      isOAuthDraftDirty({
        draft: baseline.draft,
        addPerms: { ...baseline.perms, gcpSaBuilder: true },
        callbackUrlInput: '',
        oauthState: '',
        baseline,
        hasSessionListener: false,
      })
    ).toBe(true);
  });

  it('detects state invalidation and cleared error fields on draft updates', () => {
    const baseline = createInitialOAuthBaseline(
      makeConfig(),
      [],
      undefined,
      'https://app.example.com'
    ).draft;

    expect(shouldInvalidateOAuthState(baseline, { ...baseline, account_remark: 'New' })).toBe(
      false
    );
    expect(getClearedOAuthErrorFields(baseline, { ...baseline, account_remark: 'New' })).toEqual(
      []
    );

    expect(shouldInvalidateOAuthState(baseline, { ...baseline, redirect_uri: 'http://x' })).toBe(
      true
    );
    expect(getClearedOAuthErrorFields(baseline, { ...baseline, redirect_uri: 'http://x' })).toEqual(
      ['redirect_uri']
    );

    expect(
      getClearedOAuthErrorFields(baseline, { ...baseline, reuse_account_id: 'acc-1' })
    ).toEqual(['client_id', 'client_secret']);
  });

  it('validates open OAuth fields with saved-draft and reuse-account exemptions', () => {
    const config = makeConfig({
      oauth_draft: {
        account_remark: 'Saved',
        reuse_account_id: '',
        client_id: 'saved-cid',
        client_secret: '',
        redirect_uri: 'https://app.example.com/api/oauth/callback',
        scope_mode: 'readonly',
      },
    });
    const emptyDraft = {
      account_remark: 'Test',
      reuse_account_id: '',
      client_id: '  ',
      client_secret: '  ',
      redirect_uri: '  ',
      scope_mode: 'readonly' as const,
    };

    expect(validateOpenOAuthFields(emptyDraft, makeConfig())).toEqual({
      client_id: '请填写 Client ID',
      client_secret: '请填写 Client Secret',
      redirect_uri: '请填写 Redirect URI',
    });

    expect(
      validateOpenOAuthFields(
        {
          ...emptyDraft,
          client_id: 'saved-cid',
          redirect_uri: 'https://app.example.com/api/oauth/callback',
        },
        config
      )
    ).toEqual({
      client_id: undefined,
      client_secret: undefined,
      redirect_uri: undefined,
    });

    expect(
      validateOpenOAuthFields(
        {
          ...emptyDraft,
          reuse_account_id: 'acc-1',
          redirect_uri: 'https://app.example.com/api/oauth/callback',
        },
        makeConfig()
      )
    ).toEqual({
      client_id: undefined,
      client_secret: undefined,
      redirect_uri: undefined,
    });

    expect(validateExchangeCodeFields('   ')).toEqual({
      callbackUrlInput: '请粘贴回调 URL 或授权码',
    });
    expect(validateExchangeCodeFields('4/valid-code')).toEqual({
      callbackUrlInput: undefined,
    });
  });
});
