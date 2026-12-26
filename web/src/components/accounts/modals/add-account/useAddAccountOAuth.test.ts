import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import * as appDomainsStore from '../../../../stores/appDomainsStore';
import { getToasts } from '../../../../stores/toastStore';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeConfig,
} from '../../../../test/fixtures';
import { useAddAccountOAuth } from './useAddAccountOAuth';

function setupHook(overrides: Partial<Parameters<typeof useAddAccountOAuth>[0]> = {}) {
  const onOAuthSessionChange = vi.fn();
  const onClearOAuthSession = vi.fn();
  const onClose = vi.fn();
  const setSubmitError = vi.fn();
  const setBusy = vi.fn();
  vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
  vi.spyOn(appDomainsStore, 'refreshConfig').mockResolvedValue(undefined);

  const hook = renderHook(
    (props: Partial<Parameters<typeof useAddAccountOAuth>[0]>) =>
      useAddAccountOAuth({
        config: makeConfig(),
        oauthAccounts: [],
        onOAuthSessionChange,
        onClearOAuthSession,
        onClose,
        submitError: '',
        setSubmitError,
        setBusy,
        ...overrides,
        ...props,
      }),
    { initialProps: {} }
  );

  return {
    ...hook,
    onOAuthSessionChange,
    onClearOAuthSession,
    onClose,
    setSubmitError,
    setBusy,
  };
}

describe('useAddAccountOAuth', () => {
  it('clears field errors, invalidates oauthState on credential changes, and clears submitError', async () => {
    const { result, setSubmitError, onOAuthSessionChange } = setupHook({
      submitError: 'previous error',
      oauthSession: {
        account_remark: 'Acc',
        reuse_account_id: '',
        redirect_uri: 'http://127.0.0.1:53682/',
        scope_mode: 'readonly',
        perms: { driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false },
        oauthState: 'state-1',
        callbackUrlInput: '',
      },
    });

    await act(async () => {
      await result.current.handleOpenOAuth();
    });
    expect(result.current.oauthErrors.client_id).toBe('请填写 Client ID');
    expect(result.current.oauthErrors.client_secret).toBe('请填写 Client Secret');

    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        client_id: 'cid-1',
        client_secret: 'sec-1',
      });
    });

    expect(result.current.oauthErrors.client_id).toBeUndefined();
    expect(result.current.oauthErrors.client_secret).toBeUndefined();
    expect(setSubmitError).toHaveBeenCalledWith('');
    expect(onOAuthSessionChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ oauthState: '' })
    );

    act(() => {
      result.current.setCallbackUrlInput('4/code-1');
    });
    expect(onOAuthSessionChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ callbackUrlInput: '4/code-1' })
    );
  });

  it('reports API errors from handleOpenOAuth and handleExchangeCode and resets busy state', async () => {
    installFetchRouter({
      'POST /api/oauth/url': () => jsonResponse({ error: 'oauth url failed' }, 500),
      'POST /api/oauth/exchange': () => jsonResponse({ error: 'exchange failed' }, 400),
    });

    const { result, setSubmitError, setBusy } = setupHook();

    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        client_id: 'cid-1',
        client_secret: 'sec-1',
      });
    });

    await act(async () => {
      await result.current.handleOpenOAuth();
    });

    expect(setBusy).toHaveBeenCalledWith('oauth');
    expect(setBusy).toHaveBeenLastCalledWith('');
    expect(setSubmitError).toHaveBeenCalledWith('oauth url failed');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'oauth url failed' })
    );

    act(() => {
      result.current.setCallbackUrlInput('4/bad-code');
    });

    await act(async () => {
      await result.current.handleExchangeCode();
    });

    expect(setBusy).toHaveBeenCalledWith('exchange');
    expect(setBusy).toHaveBeenLastCalledWith('');
    expect(setSubmitError).toHaveBeenCalledWith('exchange failed');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'exchange failed' })
    );
  });

  it('exchanges code without oauthState and falls back to account name when email is empty', async () => {
    const calls = installFetchRouter({
      'POST /api/oauth/exchange': () =>
        makeAccount({ id: 'acc-no-email', name: 'Named Account', email: '' }),
    });

    const { result, onClose, onClearOAuthSession } = setupHook();

    act(() => {
      result.current.setCallbackUrlInput('  4/direct-code  ');
    });

    await act(async () => {
      await result.current.handleExchangeCode();
    });

    const exCall = calls.find((c) => c.url === '/api/oauth/exchange');
    expect(exCall?.body.code_or_url).toBe('4/direct-code');
    expect(exCall?.body.state).toBeUndefined();
    expect(onClearOAuthSession).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已绑定账号 Named Account' })
    );
  });

  it('rejects non-HTTPS and unsafe OAuth URLs in handleOpenOAuth without opening a window', async () => {
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    let urlToReturn = 'http://accounts.google.com/o/oauth2/auth?state=plain-http';
    installFetchRouter({
      'POST /api/oauth/url': () => ({ url: urlToReturn, state: 's-unsafe' }),
    });

    const { result, setSubmitError } = setupHook();

    act(() => {
      result.current.setDraft({
        ...result.current.draft,
        client_id: 'cid-1',
        client_secret: 'sec-1',
      });
    });

    for (const candidate of [
      'http://accounts.google.com/o/oauth2/auth?state=plain-http',
      'https://user:pass@accounts.google.com/o/oauth2/auth',
      'https:///evil.example/auth',
      'javascript:alert(1)',
    ]) {
      urlToReturn = candidate;
      await act(async () => {
        await result.current.handleOpenOAuth();
      });
    }

    expect(openSpy).not.toHaveBeenCalled();
    expect(setSubmitError).toHaveBeenCalledWith('生成的授权链接无效，请检查 OAuth 配置后重试');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '生成的授权链接无效，请检查 OAuth 配置后重试',
      })
    );
    openSpy.mockRestore();
  });
});
