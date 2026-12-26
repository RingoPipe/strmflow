import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { EditingAccountState } from '../editAccountTypes';
import { OAuthScopeReauthSection } from '../OAuthScopeReauthSection';

function makeEditingAccount(overrides: Partial<EditingAccountState> = {}): EditingAccountState {
  return {
    id: 'acc-1',
    name: '备用账号',
    email: '',
    auth_type: 'oauth',
    client_id: '',
    client_secret: '',
    refresh_token: '',
    sa_private_key: '',
    qps_limit: '6',
    enabled: true,
    read_only_lock: true,
    readOnlyLockTouched: false,
    origDriveScope: 'readonly',
    origGcpSaBuilder: false,
    origOrgGroupAdmin: false,
    driveScope: 'readonly',
    gcpSaBuilder: false,
    orgGroupAdmin: false,
    reauthRedirectUri: 'http://localhost:3000/api/oauth/callback',
    reauthUrl: '',
    reauthState: '',
    reauthCallbackInput: '',
    showAdvancedReauth: false,
    roleAdminId: '',
    roleSelectedDriveIds: [],
    roleTarget: 'reader',
    roleResults: [],
    ...overrides,
  };
}

describe('OAuthScopeReauthSection', () => {
  it('toggles GCP SA builder and org group admin switches and resets reauthUrl', async () => {
    const user = userEvent.setup();
    const onPatch = vi.fn();

    render(
      <OAuthScopeReauthSection
        editingAcc={makeEditingAccount()}
        editPermsChanged={false}
        hasNoOAuthScopes={false}
        busy=""
        onPatch={onPatch}
        onSelectDriveScope={vi.fn()}
        onManualReauthExchange={vi.fn()}
      />
    );

    await user.click(screen.getByRole('switch', { name: 'GCP 自动建 SA 权限' }));
    expect(onPatch).toHaveBeenCalledWith({ gcpSaBuilder: true, reauthUrl: '' });

    await user.click(screen.getByRole('switch', { name: '域名组织群组管理' }));
    expect(onPatch).toHaveBeenCalledWith({ orgGroupAdmin: true, reauthUrl: '' });
  });

  it('renders ReauthUrlPanel falling back to account name when email is empty', () => {
    render(
      <OAuthScopeReauthSection
        editingAcc={makeEditingAccount({
          reauthUrl: 'https://accounts.google.com/o/oauth2/auth?state=s1',
        })}
        editPermsChanged={true}
        hasNoOAuthScopes={false}
        busy=""
        onPatch={vi.fn()}
        onSelectDriveScope={vi.fn()}
        onManualReauthExchange={vi.fn()}
      />
    );

    expect(screen.getByText('备用账号')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /打开 Google 授权页/ })).toHaveAttribute(
      'href',
      'https://accounts.google.com/o/oauth2/auth?state=s1'
    );
  });

  it('hides ReauthUrlPanel completely when reauthUrl is unsafe or not HTTPS', () => {
    const { rerender } = render(
      <OAuthScopeReauthSection
        editingAcc={makeEditingAccount({
          reauthUrl: 'javascript:alert(1)',
        })}
        editPermsChanged={true}
        hasNoOAuthScopes={false}
        busy=""
        onPatch={vi.fn()}
        onSelectDriveScope={vi.fn()}
        onManualReauthExchange={vi.fn()}
      />
    );

    expect(screen.queryByText(/重新授权链接已生成/)).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /打开 Google 授权页/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /复制链接/ })).not.toBeInTheDocument();
    expect(screen.queryByText('javascript:alert(1)')).not.toBeInTheDocument();

    rerender(
      <OAuthScopeReauthSection
        editingAcc={makeEditingAccount({
          reauthUrl: 'http://accounts.google.com/o/oauth2/auth?state=s1',
        })}
        editPermsChanged={true}
        hasNoOAuthScopes={false}
        busy=""
        onPatch={vi.fn()}
        onSelectDriveScope={vi.fn()}
        onManualReauthExchange={vi.fn()}
      />
    );

    expect(screen.queryByText(/重新授权链接已生成/)).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /打开 Google 授权页/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /复制链接/ })).not.toBeInTheDocument();
    expect(
      screen.queryByText('http://accounts.google.com/o/oauth2/auth?state=s1')
    ).not.toBeInTheDocument();
  });

  it('updates redirect URI directly and disables manual exchange button while exchanging', async () => {
    const user = userEvent.setup();
    const onPatch = vi.fn();

    render(
      <OAuthScopeReauthSection
        editingAcc={makeEditingAccount({ showAdvancedReauth: true, reauthRedirectUri: '' })}
        editPermsChanged={false}
        hasNoOAuthScopes={false}
        busy="edit_exchange"
        onPatch={onPatch}
        onSelectDriveScope={vi.fn()}
        onManualReauthExchange={vi.fn()}
      />
    );

    await user.type(screen.getByLabelText('回调 URI'), 'h');
    expect(onPatch).toHaveBeenCalledWith({ reauthRedirectUri: 'h', reauthUrl: '' });

    const exchangeBtn = screen.getByRole('button', { name: '换取中...' });
    expect(exchangeBtn).toBeDisabled();
  });
});
