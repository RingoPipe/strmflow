import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeConfig, makeDrive, makePool } from '../../test/fixtures';
import type { OAuthStudioModalsProps } from './OAuthStudioModals';
import { OAuthStudioModals } from './OAuthStudioModals';

vi.mock('../accounts/modals/DiscoveredDrivesModal', () => ({
  DiscoveredDrivesModal: ({
    open,
    discovered,
  }: {
    open: boolean;
    discovered: { email: string };
  }) => (open ? <div data-testid="mock-discovered-modal">{discovered.email}</div> : null),
}));

vi.mock('../accounts/modals/EditAccountModal', () => ({
  EditAccountModal: ({
    open,
    account,
    reauthSession,
    defaultOAuthRedirectUri,
  }: {
    open: boolean;
    account: { id: string; name: string };
    reauthSession: { accountId: string } | null;
    defaultOAuthRedirectUri?: string;
  }) =>
    open ? (
      <div
        data-testid="mock-edit-modal"
        data-reauth-account={reauthSession ? reauthSession.accountId : 'none'}
        data-default-redirect-uri={defaultOAuthRedirectUri ?? ''}
      >
        {account.name}
      </div>
    ) : null,
}));

vi.mock('../accounts/modals/AddAccountModal', () => ({
  AddAccountModal: ({
    open,
    initialScopeMode,
    config,
  }: {
    open: boolean;
    initialScopeMode?: string;
    config: { server: { oauth_redirect_uri?: string }; oauth_draft?: { redirect_uri?: string } };
  }) =>
    open ? (
      <div
        data-testid="mock-add-modal"
        data-server-redirect-uri={config.server.oauth_redirect_uri ?? ''}
        data-draft-redirect-uri={config.oauth_draft?.redirect_uri ?? ''}
      >
        {initialScopeMode ?? 'default'}
      </div>
    ) : null,
}));

vi.mock('../accounts/maintenance/InvalidAccountAuditModal', () => ({
  InvalidAccountAuditModal: ({ open }: { open: boolean }) =>
    open ? <div data-testid="mock-audit-modal">audit</div> : null,
}));

vi.mock('../accounts/modals/DirectSaCleanupModal', () => ({
  DirectSaCleanupModal: ({
    open,
    selectedSas,
  }: {
    open: boolean;
    selectedSas: Array<{ id: string }>;
  }) => (open ? <div data-testid="mock-direct-cleanup-modal">{selectedSas.length}</div> : null),
}));

function makeBaseProps(
  overrides: Partial<OAuthStudioModalsProps['modalState']> = {}
): OAuthStudioModalsProps {
  return {
    domain: {
      config: makeConfig(),
      accounts: [makeAccount({ id: 'acc-1', name: '主账号' })],
      pools: [makePool()],
      drives: [makeDrive()],
      accountDriveRoles: [],
      activeJobs: [],
    },
    modalState: {
      discovered: null,
      editingAccount: null,
      showAddModal: false,
      addInitialScopeMode: undefined,
      addOAuthSession: null,
      editReauthSession: null,
      showAuditModal: false,
      directCleanupSas: null,
      ...overrides,
    },
    actions: {
      onCloseDiscovered: vi.fn(),
      onCloseEdit: vi.fn(),
      onCloseAdd: vi.fn(),
      onAddOAuthSessionChange: vi.fn(),
      onClearAddOAuthSession: vi.fn(),
      onEditReauthSessionChange: vi.fn(),
      onClearEditReauthSession: vi.fn(),
      onCloseAudit: vi.fn(),
      onCloseDirectCleanup: vi.fn(),
      onDirectCleanupCompleted: vi.fn().mockResolvedValue(undefined),
    },
  };
}

describe('OAuthStudioModals', () => {
  it('renders lifecycle and maintenance modals when active and forwards matching reauthSession', async () => {
    const account = makeAccount({ id: 'acc-1', name: '主账号' });
    const sa = makeAccount({ id: 'sa-1', name: 'SA-01', auth_type: 'service_account' });

    render(
      <OAuthStudioModals
        {...makeBaseProps({
          discovered: { accountId: 'acc-1', email: 'main@example.com', shared_drives: [] },
          editingAccount: account,
          showAddModal: true,
          addInitialScopeMode: 'drive',
          editReauthSession: {
            accountId: 'acc-1',
            driveScope: 'readwrite',
            gcpSaBuilder: false,
            orgGroupAdmin: false,
            reauthRedirectUri: 'http://localhost/callback',
            reauthUrl: 'https://accounts.google.com/auth',
            reauthState: 'state-1',
            reauthCallbackInput: '',
            showAdvancedReauth: false,
          },
          showAuditModal: true,
          directCleanupSas: [sa],
        })}
      />
    );

    expect(await screen.findByTestId('mock-discovered-modal')).toHaveTextContent(
      'main@example.com'
    );
    const editModal = await screen.findByTestId('mock-edit-modal');
    expect(editModal).toHaveTextContent('主账号');
    expect(editModal).toHaveAttribute('data-reauth-account', 'acc-1');
    expect(await screen.findByTestId('mock-add-modal')).toHaveTextContent('drive');
    expect(await screen.findByTestId('mock-audit-modal')).toBeInTheDocument();
    expect(await screen.findByTestId('mock-direct-cleanup-modal')).toHaveTextContent('1');
  });

  it('drops mismatched editReauthSession and hides DirectSaCleanupModal when directCleanupSas is empty', async () => {
    const account = makeAccount({ id: 'acc-2', name: '副账号' });

    render(
      <OAuthStudioModals
        {...makeBaseProps({
          editingAccount: account,
          editReauthSession: {
            accountId: 'acc-1',
            driveScope: 'readwrite',
            gcpSaBuilder: false,
            orgGroupAdmin: false,
            reauthRedirectUri: 'http://localhost/callback',
            reauthUrl: 'https://accounts.google.com/auth',
            reauthState: 'state-1',
            reauthCallbackInput: '',
            showAdvancedReauth: false,
          },
          directCleanupSas: [],
        })}
      />
    );

    const editModal = await screen.findByTestId('mock-edit-modal');
    expect(editModal).toHaveAttribute('data-reauth-account', 'none');
    expect(screen.queryByTestId('mock-direct-cleanup-modal')).not.toBeInTheDocument();
  });

  it('sanitizes unsafe config redirect URIs before passing to EditAccountModal and AddAccountModal', async () => {
    const account = makeAccount({ id: 'acc-1', name: '主账号' });
    const base = makeBaseProps({ editingAccount: account, showAddModal: true });
    base.domain.config = makeConfig({
      server: {
        ...base.domain.config.server,
        oauth_redirect_uri: 'javascript:alert(1)',
      },
      oauth_draft: {
        account_remark: '',
        client_id: 'cid',
        client_secret: '',
        redirect_uri: 'data:text/html,evil',
        scope_mode: 'readonly',
      },
    });

    render(<OAuthStudioModals {...base} />);

    const editModal = await screen.findByTestId('mock-edit-modal');
    expect(editModal).toHaveAttribute('data-default-redirect-uri', '');

    const addModal = await screen.findByTestId('mock-add-modal');
    expect(addModal).toHaveAttribute('data-server-redirect-uri', '');
    expect(addModal).toHaveAttribute('data-draft-redirect-uri', '');
  });
});
