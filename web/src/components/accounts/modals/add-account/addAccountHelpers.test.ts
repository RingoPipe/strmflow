import { describe, expect, it } from 'vitest';
import { makeAccount, makeConfig } from '../../../../test/fixtures';
import {
  buildInitialOAuthDraft,
  buildOAuthSubmissionDraft,
  createInitialManualAccount,
  resolveDefaultAccountRemark,
  validateManualAccount,
} from './addAccountHelpers';

describe('addAccountHelpers', () => {
  describe('resolveDefaultAccountRemark', () => {
    it('maps preset initialScopeMode values to contextual remarks', () => {
      expect(resolveDefaultAccountRemark('gcp_sa_builder', 'Saved')).toBe('GCP SA 建号账号');
      expect(resolveDefaultAccountRemark('org_group_admin', 'Saved')).toBe('域名群组管理员');
      expect(resolveDefaultAccountRemark('readwrite', 'Saved')).toBe('共享盘管理员账号');
      expect(resolveDefaultAccountRemark('readonly', 'Saved')).toBe('Google 账号');
      expect(resolveDefaultAccountRemark('full_admin_all', 'Saved')).toBe('Google 账号');
    });

    it('falls back to saved remark or default when initialScopeMode is omitted', () => {
      expect(resolveDefaultAccountRemark(undefined, 'My Custom Remark')).toBe('My Custom Remark');
      expect(resolveDefaultAccountRemark(undefined, '')).toBe('Google 账号');
      expect(resolveDefaultAccountRemark(undefined, undefined)).toBe('Google 账号');
    });
  });

  describe('buildInitialOAuthDraft', () => {
    it('auto-selects first OAuth account for reuse when initialScopeMode is provided', () => {
      const config = makeConfig({
        oauth_draft: {
          account_remark: 'Old Remark',
          client_id: 'cid-1',
          client_secret: 'sec-1',
          redirect_uri: '',
          scope_mode: 'readonly',
        },
      });
      const oauthAccounts = [makeAccount({ id: 'acc-1', name: 'Primary' })];

      const draft = buildInitialOAuthDraft(
        config,
        oauthAccounts,
        'gcp_sa_builder',
        'https://panel.example.com'
      );

      expect(draft).toEqual({
        account_remark: 'GCP SA 建号账号',
        reuse_account_id: 'acc-1',
        client_id: 'cid-1',
        client_secret: 'sec-1',
        redirect_uri: 'https://panel.example.com/api/oauth/callback',
        scope_mode: 'gcp_sa_builder',
      });
    });

    it('preserves saved draft fields and does not auto-select reuse without initialScopeMode', () => {
      const config = makeConfig({
        oauth_draft: {
          account_remark: 'Saved Account',
          client_id: 'cid-saved',
          client_secret: 'sec-saved',
          redirect_uri: 'http://127.0.0.1:53682/',
          scope_mode: 'readwrite',
        },
      });
      const oauthAccounts = [makeAccount({ id: 'acc-1', name: 'Primary' })];

      const draft = buildInitialOAuthDraft(
        config,
        oauthAccounts,
        undefined,
        'https://panel.example.com'
      );

      expect(draft.account_remark).toBe('Saved Account');
      expect(draft.reuse_account_id).toBe('');
      expect(draft.redirect_uri).toBe('http://127.0.0.1:53682/');
      expect(draft.scope_mode).toBe('readwrite');
    });

    it('prefers server.oauth_redirect_uri over saved draft and window origin', () => {
      const base = makeConfig();
      const config = makeConfig({
        server: {
          ...base.server,
          oauth_redirect_uri: 'https://gdw.example.com/api/auth/callback',
        },
        oauth_draft: {
          account_remark: 'Saved Account',
          client_id: 'cid-saved',
          client_secret: 'sec-saved',
          redirect_uri: 'http://127.0.0.1:53682/',
          scope_mode: 'readwrite',
        },
      });

      const draft = buildInitialOAuthDraft(config, [], undefined, 'https://panel.example.com');
      expect(draft.redirect_uri).toBe('https://gdw.example.com/api/auth/callback');
    });
  });

  describe('buildOAuthSubmissionDraft', () => {
    it('derives scope_mode and custom_scopes from selected permissions', () => {
      const base = buildInitialOAuthDraft(makeConfig(), [], undefined, 'http://localhost:8686');
      const submitted = buildOAuthSubmissionDraft(base, {
        driveScope: 'readwrite',
        gcpSaBuilder: true,
        orgGroupAdmin: false,
      });

      expect(submitted.scope_mode).toBe('full_admin_all');
      expect(submitted.custom_scopes).toEqual([
        'https://www.googleapis.com/auth/drive',
        'https://www.googleapis.com/auth/cloud-platform',
      ]);
    });
  });

  describe('validateManualAccount', () => {
    it('rejects missing or whitespace-only required fields', () => {
      const empty = createInitialManualAccount();
      expect(validateManualAccount(empty)).toBe('请填写完整字段');

      expect(
        validateManualAccount({
          name: 'Acc',
          client_id: 'cid',
          client_secret: '   ',
          refresh_token: 'rt',
          read_only_lock: true,
        })
      ).toBe('请填写完整字段');
    });

    it('accepts complete manual account fields', () => {
      expect(
        validateManualAccount({
          name: 'Acc',
          client_id: 'cid',
          client_secret: 'sec',
          refresh_token: 'rt',
          read_only_lock: false,
        })
      ).toBeNull();
    });
  });
});
