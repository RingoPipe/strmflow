import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { AccountDriveRole, GoogleAccount } from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';
import { ConfirmProvider } from '../../../ui/ConfirmDialog';
import { TooltipProvider } from '../../../ui/Tooltip';
import * as appDomainsStore from '../../../../stores/appDomainsStore';
import { getToasts } from '../../../../stores/toastStore';
import { EditAccountModal, type EditAccountModalProps } from '../EditAccountModal';

const {
  saveAccountMock,
  generateOAuthUrlMock,
  exchangeOAuthCodeMock,
  updateAccountDriveRolesMock,
} = vi.hoisted(() => ({
  saveAccountMock: vi.fn(),
  generateOAuthUrlMock: vi.fn(),
  exchangeOAuthCodeMock: vi.fn(),
  updateAccountDriveRolesMock: vi.fn(),
}));

vi.mock('../../../../api/accounts', () => ({
  accountsApi: {
    saveAccount: saveAccountMock,
    generateOAuthUrl: generateOAuthUrlMock,
    exchangeOAuthCode: exchangeOAuthCodeMock,
    updateAccountDriveRoles: updateAccountDriveRolesMock,
  },
}));

function makeAccount(overrides: Partial<GoogleAccount> = {}): GoogleAccount {
  return {
    id: 'acc-1',
    name: '主 OAuth 账号',
    email: 'owner@example.com',
    auth_type: 'oauth',
    client_id: 'cid-orig',
    client_secret: 'csec-orig',
    refresh_token: 'rtok-orig',
    oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    qps_limit: 6,
    enabled: true,
    read_only_lock: true,
    created_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

function makeDrive(overrides: Partial<DriveRecord> = {}): DriveRecord {
  return {
    drive_id: 'drv-1',
    account_id: 'acc-1',
    drive_name: '影视共享盘 A',
    remark: '',
    is_team_drive: true,
    start_page_token: '100',
    watch_channel_id: '',
    watch_resource_id: '',
    watch_expiration: null,
    total_nodes: 1000,
    last_full_sync_at: null,
    last_inc_sync_at: null,
    ...overrides,
  };
}

function renderModal(overrides: Partial<EditAccountModalProps> = {}) {
  const adminAccount = makeAccount({
    id: 'acc-admin',
    name: '管理员账号',
    email: 'admin@example.com',
    read_only_lock: false,
    oauth_scopes: 'https://www.googleapis.com/auth/drive',
  });
  const account = overrides.account ?? makeAccount();
  const props: EditAccountModalProps = {
    account,
    accounts: [account, adminAccount],
    drives: [
      makeDrive({ drive_id: 'drv-1', drive_name: '影视共享盘 A' }),
      makeDrive({ drive_id: 'drv-2', drive_name: '备份共享盘 B' }),
      makeDrive({ drive_id: 'root', drive_name: '我的云端硬盘', is_team_drive: false }),
    ],
    accountDriveRoles: [
      {
        account_id: account.id,
        drive_id: 'drv-1',
        role: 'reader',
        can_read: true,
        can_upload: false,
        can_trash_move: false,
        error: '',
        checked_at: '2026-01-01T00:00:00Z',
      } as AccountDriveRole,
    ],
    onClose: vi.fn(),
    ...overrides,
  };
  const onRefreshAll = vi
    .spyOn(appDomainsStore, 'refreshAccountsDomain')
    .mockResolvedValue(undefined);

  const view = render(
    <TooltipProvider>
      <EditAccountModal {...props} />
    </TooltipProvider>
  );

  return { ...view, props, onRefreshAll };
}

describe('EditAccountModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    saveAccountMock.mockResolvedValue({});
    generateOAuthUrlMock.mockResolvedValue({
      url: 'https://accounts.google.com/o/oauth2/auth?x=1',
      state: 'reauth-state-1',
    });
    exchangeOAuthCodeMock.mockResolvedValue({ id: 'acc-1', name: '主 OAuth 账号' });
    updateAccountDriveRolesMock.mockResolvedValue({
      target_account_id: 'acc-1',
      target_email: 'owner@example.com',
      role: 'writer',
      results: [
        {
          drive_id: 'drv-1',
          drive_name: '影视共享盘 A',
          ok: true,
          action: 'updated',
          effective_role: 'writer',
          note: '',
          error: '',
        },
      ],
    });
  });

  it('validates empty remark name and saves OAuth account updates', async () => {
    const user = userEvent.setup();
    const { props, onRefreshAll } = renderModal();

    expect(screen.getByText('编辑账号 - 主 OAuth 账号')).toBeInTheDocument();

    const nameInput = screen.getByDisplayValue('主 OAuth 账号');
    await user.clear(nameInput);
    await user.click(screen.getByRole('button', { name: '保存修改' }));

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写账号备注名称' })
    );
    expect(saveAccountMock).not.toHaveBeenCalled();

    await user.type(nameInput, '主 OAuth 账号 v2');
    await user.click(screen.getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'acc-1',
          name: '主 OAuth 账号 v2',
          auth_type: 'oauth',
          qps_limit: 6,
          enabled: true,
        })
      );
    });
    expect(saveAccountMock.mock.calls[0][0]).not.toHaveProperty('read_only_lock');
    expect(props.onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '账号凭证已更新' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('renders Service Account fields and omits OAuth scope section', () => {
    const saAccount = makeAccount({
      id: 'sa-1',
      name: 'SA 节点 01',
      email: 'sa01@proj.iam.gserviceaccount.com',
      auth_type: 'service_account',
      oauth_scopes: '',
      read_only_lock: true,
    });

    renderModal({ account: saAccount });

    expect(screen.getByPlaceholderText('留空保持原私钥不变')).toBeInTheDocument();
    expect(screen.getByText(/Service Account 通过本地私钥实时签发 JWT/)).toBeInTheDocument();
    expect(screen.queryByText('OAuth 授权权限范围')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重新授权' })).not.toBeInTheDocument();
  });

  it('handles OAuth scope changes, empty-scope validation, and reauth URL generation', async () => {
    const user = userEvent.setup();
    renderModal();

    // Selecting "不申请 Drive" with no other scopes triggers empty-scope warning
    await user.click(screen.getByRole('button', { name: '不申请 Drive' }));
    expect(screen.getByText('权限已变更 · 需重新授权')).toBeInTheDocument();
    expect(
      screen.getByText('请至少保留一项授权权限，否则无法生成有效的 Google OAuth 链接。')
    ).toBeInTheDocument();

    const saveReauthBtn = screen.getByRole('button', { name: '保存并生成授权链接' });
    await user.click(saveReauthBtn);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请至少保留一项 OAuth 授权权限' })
    );
    expect(generateOAuthUrlMock).not.toHaveBeenCalled();

    // Enable readwrite scope and generate reauth URL
    await user.click(screen.getByRole('button', { name: '读写与共享盘管理' }));
    await user.click(screen.getByRole('button', { name: '保存并生成授权链接' }));

    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'acc-1',
        })
      );
      expect(saveAccountMock.mock.calls[0][0]).not.toHaveProperty('read_only_lock');
      expect(generateOAuthUrlMock).toHaveBeenCalledWith(
        expect.objectContaining({
          target_account_id: 'acc-1',
          scope_mode: 'readwrite',
          custom_scopes: ['https://www.googleapis.com/auth/drive'],
        })
      );
    });

    expect(
      screen.getByText('重新授权链接已生成（完成后将自动原位更新当前账号）')
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭' })).toBeInTheDocument();
  });

  it('supports manual callback URI preset and code exchange flow', async () => {
    const user = userEvent.setup();
    const { props } = renderModal();

    await user.click(
      screen.getByRole('button', { name: /桌面端 \/ rclone 客户端（localhost 回调）/ })
    );
    await user.click(screen.getByRole('button', { name: '127.0.0.1 本地回调' }));
    expect(screen.getByDisplayValue('http://127.0.0.1')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'rclone 本地回调' }));
    expect(screen.getByDisplayValue('http://127.0.0.1:53682/')).toBeInTheDocument();

    // Empty callback input triggers validation error
    await user.click(screen.getByRole('button', { name: '手动完成更新' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请粘贴回调 URL 或授权码' })
    );
    expect(exchangeOAuthCodeMock).not.toHaveBeenCalled();

    const callbackInput = screen.getByPlaceholderText(
      '如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=...'
    );
    await user.type(callbackInput, 'http://127.0.0.1:53682/?code=test-code');
    await user.click(screen.getByRole('button', { name: '手动完成更新' }));

    await waitFor(() => {
      expect(exchangeOAuthCodeMock).toHaveBeenCalledWith(
        'http://127.0.0.1:53682/?code=test-code',
        expect.objectContaining({
          redirect_uri: 'http://127.0.0.1:53682/',
          target_account_id: 'acc-1',
        })
      );
    });
    expect(props.onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '已原位更新账号「主 OAuth 账号」的授权权限与令牌',
      })
    );
  });

  it('updates shared drive roles and displays per-drive results', async () => {
    const user = userEvent.setup();
    renderModal();

    // Non-team drive should not appear in shared drives list
    expect(screen.queryByText('我的云端硬盘')).not.toBeInTheDocument();
    expect(screen.getByText('影视共享盘 A')).toBeInTheDocument();
    expect(screen.getByText('备份共享盘 B')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '全选' }));
    expect(screen.getByRole('button', { name: '应用到所选 (2)' })).toBeEnabled();

    await user.click(screen.getByRole('button', { name: '清空' }));
    expect(screen.getByRole('button', { name: '应用到所选 (0)' })).toBeDisabled();

    await user.click(screen.getByLabelText(/影视共享盘 A/));
    await user.click(screen.getByRole('button', { name: '应用到所选 (1)' }));

    await waitFor(() => {
      expect(updateAccountDriveRolesMock).toHaveBeenCalledWith(
        'acc-1',
        'acc-admin',
        ['drv-1'],
        'reader'
      );
    });
    expect(screen.getByText('已更新')).toBeInTheDocument();
    const roleStatus = screen
      .getAllByRole('status')
      .find((el) => el.textContent?.includes('影视共享盘 A'));
    expect(roleStatus).toBeDefined();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '已完成 1/1 个共享盘的云端角色调整并刷新缓存',
      })
    );

    updateAccountDriveRolesMock.mockResolvedValueOnce({
      target_account_id: 'acc-1',
      target_email: 'owner@example.com',
      role: 'reader',
      results: [
        {
          drive_id: 'drv-1',
          drive_name: '影视共享盘 A',
          ok: false,
          action: 'failed',
          effective_role: '',
          note: '',
          error: '权限不足，无法调整共享盘角色',
        },
      ],
    });
    await user.click(screen.getByRole('button', { name: '应用到所选 (1)' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('权限不足，无法调整共享盘角色');
  });

  it('persists explicit read_only_lock switch toggles when saving credentials', async () => {
    const user = userEvent.setup();
    const { props } = renderModal();

    const roSwitch = screen.getByRole('switch', { name: /^只读保护/ });
    expect(roSwitch).toHaveAttribute('aria-checked', 'true');
    await user.click(roSwitch);
    expect(roSwitch).toHaveAttribute('aria-checked', 'false');
    expect(screen.getByText('允许读写')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'acc-1',
          read_only_lock: false,
        })
      );
    });
    expect(props.onClose).toHaveBeenCalledTimes(1);
  });

  it('inherits global defaultOAuthRedirectUri and allows resetting after temporary override', async () => {
    const user = userEvent.setup();
    renderModal({
      defaultOAuthRedirectUri: 'https://gdw.example.com/api/auth/callback',
    });

    await user.click(
      screen.getByRole('button', { name: /桌面端 \/ rclone 客户端（localhost 回调）/ })
    );
    expect(
      screen.getByDisplayValue('https://gdw.example.com/api/auth/callback')
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '127.0.0.1 本地回调' }));
    expect(screen.getByDisplayValue('http://127.0.0.1')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '默认回调' }));
    expect(
      screen.getByDisplayValue('https://gdw.example.com/api/auth/callback')
    ).toBeInTheDocument();
  });

  it('reconciles live account unlock on focus refresh and omits unmodified read_only_lock on save', async () => {
    const user = userEvent.setup();
    const initialAccount = makeAccount({
      id: 'acc-1',
      read_only_lock: true,
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    });
    const onClearReauthSession = vi.fn();
    const { rerender, props, onRefreshAll } = renderModal({
      account: initialAccount,
      onClearReauthSession,
    });

    await user.click(screen.getByRole('button', { name: '读写与共享盘管理' }));
    await user.click(screen.getByRole('button', { name: '保存并生成授权链接' }));
    await waitFor(() => {
      expect(generateOAuthUrlMock).toHaveBeenCalledTimes(1);
    });
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Returning focus during active reauth triggers a live refresh
    window.dispatchEvent(new Event('focus'));
    await waitFor(() => {
      expect(onRefreshAll).toHaveBeenCalledTimes(2);
    });

    // Live account update arrives after out-of-band /api/oauth/callback completes
    const unlockedAccount = makeAccount({
      id: 'acc-1',
      read_only_lock: false,
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
    });
    rerender(
      <TooltipProvider>
        <EditAccountModal {...props} account={unlockedAccount} accounts={[unlockedAccount]} />
      </TooltipProvider>
    );

    const roSwitch = screen.getByRole('switch', { name: /^只读保护/ });
    expect(roSwitch).toHaveAttribute('aria-checked', 'false');
    expect(onClearReauthSession).toHaveBeenCalledTimes(1);

    // Editing remark and saving without toggling lock switch must omit read_only_lock
    saveAccountMock.mockClear();
    const nameInput = screen.getByDisplayValue('主 OAuth 账号');
    await user.clear(nameInput);
    await user.type(nameInput, '主 OAuth 账号 · 读写');
    await user.click(screen.getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'acc-1',
          name: '主 OAuth 账号 · 读写',
        })
      );
    });
    expect(saveAccountMock.mock.calls[0][0]).not.toHaveProperty('read_only_lock');
  });

  it('persists explicit read_only_lock toggle for Service Accounts', async () => {
    const user = userEvent.setup();
    const saAccount = makeAccount({
      id: 'sa-1',
      name: 'SA 节点 01',
      auth_type: 'service_account',
      oauth_scopes: '',
      read_only_lock: true,
    });
    renderModal({ account: saAccount });

    const roSwitch = screen.getByRole('switch', { name: /^只读保护/ });
    await user.click(roSwitch);
    await user.click(screen.getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 'sa-1',
          auth_type: 'service_account',
          read_only_lock: false,
        })
      );
    });
  });

  it('passes active reauthState during raw code manual exchange and clears lifted session', async () => {
    const user = userEvent.setup();
    const onClearReauthSession = vi.fn();
    renderModal({
      reauthSession: {
        accountId: 'acc-1',
        driveScope: 'readwrite',
        gcpSaBuilder: false,
        orgGroupAdmin: false,
        reauthRedirectUri: 'http://127.0.0.1:53682/',
        reauthUrl: 'https://accounts.google.com/o/oauth2/auth?state=reauth-state-restored',
        reauthState: 'reauth-state-restored',
        reauthCallbackInput: '',
        showAdvancedReauth: true,
      },
      onClearReauthSession,
    });

    expect(screen.getByDisplayValue('http://127.0.0.1:53682/')).toBeInTheDocument();
    const callbackInput = screen.getByPlaceholderText(
      '如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=...'
    );
    await user.type(callbackInput, '4/0Araw-reauth-code');
    await user.click(screen.getByRole('button', { name: '手动完成更新' }));

    await waitFor(() => {
      expect(exchangeOAuthCodeMock).toHaveBeenCalledWith(
        '4/0Araw-reauth-code',
        expect.objectContaining({
          redirect_uri: 'http://127.0.0.1:53682/',
          target_account_id: 'acc-1',
        }),
        'reauth-state-restored'
      );
    });
    expect(onClearReauthSession).toHaveBeenCalledTimes(1);
  });

  it('confirms before discarding unsaved edits on Escape or footer Cancel and blocks close while busy', async () => {
    const user = userEvent.setup();
    let resolveSave!: (value: unknown) => void;
    saveAccountMock.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSave = resolve;
        })
    );

    const onClose = vi.fn();
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
    const account = makeAccount();
    render(
      <ConfirmProvider>
        <TooltipProvider>
          <EditAccountModal
            account={account}
            accounts={[account]}
            drives={[]}
            accountDriveRoles={[]}
            onClose={onClose}
          />
        </TooltipProvider>
      </ConfirmProvider>
    );

    const nameInput = screen.getByDisplayValue('主 OAuth 账号');
    await user.type(nameInput, ' 已编辑');

    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '保存修改' }));
    expect(screen.getByRole('button', { name: '保存中...' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '取消' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();

    resolveSave({});
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('edits OAuth and SA credentials, QPS limit, enabled switch, and surfaces save errors', async () => {
    const user = userEvent.setup();
    saveAccountMock.mockRejectedValueOnce(new Error('保存失败：凭证冲突'));
    const { props, unmount } = renderModal();

    const clientIdInput = screen.getByLabelText('Client ID');
    await user.clear(clientIdInput);
    await user.type(clientIdInput, 'cid-updated');

    const clientSecretInput = screen.getByLabelText('Client Secret');
    await user.clear(clientSecretInput);
    await user.type(clientSecretInput, 'csec-updated');

    const refreshTokenInput = screen.getByLabelText('Refresh Token');
    await user.clear(refreshTokenInput);
    await user.type(refreshTokenInput, 'rtok-updated');

    const qpsInput = screen.getByPlaceholderText('留空继承全局默认');
    await user.clear(qpsInput);
    await user.type(qpsInput, '12');

    const enabledSwitch = screen.getByRole('switch', { name: /^账号启用/ });
    await user.click(enabledSwitch);
    expect(screen.getByText('已禁用（不参与调度）')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '保存失败：凭证冲突' })
      );
    });
    expect(props.onClose).not.toHaveBeenCalled();

    saveAccountMock.mockResolvedValueOnce({});
    await user.click(screen.getByRole('button', { name: '保存修改' }));
    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenLastCalledWith(
        expect.objectContaining({
          id: 'acc-1',
          client_id: 'cid-updated',
          client_secret: 'csec-updated',
          refresh_token: 'rtok-updated',
          qps_limit: 12,
          enabled: false,
        })
      );
    });
    unmount();

    const saAccount = makeAccount({
      id: 'sa-2',
      name: 'SA 节点 02',
      auth_type: 'service_account',
      oauth_scopes: '',
      read_only_lock: true,
    });
    renderModal({ account: saAccount });
    const saKeyInput = screen.getByPlaceholderText('留空保持原私钥不变');
    await user.type(saKeyInput, '-----BEGIN PRIVATE KEY-----');
    await user.click(screen.getByRole('button', { name: '保存修改' }));

    await waitFor(() => {
      expect(saveAccountMock).toHaveBeenLastCalledWith(
        expect.objectContaining({
          id: 'sa-2',
          sa_private_key: '-----BEGIN PRIVATE KEY-----',
        })
      );
    });
  });

  it('handles reauth URL generation errors, manual exchange errors, and drive role selector changes and errors', async () => {
    const user = userEvent.setup();
    renderModal();

    // Empty name blocks reauth generation
    const nameInput = screen.getByDisplayValue('主 OAuth 账号');
    await user.clear(nameInput);
    await user.click(screen.getByRole('button', { name: '重新授权' }));
    expect(generateOAuthUrlMock).not.toHaveBeenCalled();
    await user.type(nameInput, '主 OAuth 账号');

    // Reauth generation API error
    generateOAuthUrlMock.mockRejectedValueOnce(new Error('oauth url failed'));
    await user.click(screen.getByRole('button', { name: '重新授权' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'oauth url failed' })
      );
    });

    // Unsafe non-HTTPS reauth URLs are rejected up front
    for (const unsafeUrl of [
      'javascript:alert(1)',
      'http://accounts.google.com/o/oauth2/auth?state=plain',
    ]) {
      generateOAuthUrlMock.mockResolvedValueOnce({
        url: unsafeUrl,
        state: 'unsafe-state',
      });
      await user.click(screen.getByRole('button', { name: '重新授权' }));
      await waitFor(() => {
        expect(getToasts()).toContainEqual(
          expect.objectContaining({
            type: 'error',
            text: '生成的授权链接无效，请检查 OAuth 配置后重试',
          })
        );
      });
      expect(screen.queryByText(unsafeUrl)).not.toBeInTheDocument();
    }

    // Manual exchange API error
    await user.click(
      screen.getByRole('button', { name: /桌面端 \/ rclone 客户端（localhost 回调）/ })
    );
    exchangeOAuthCodeMock.mockRejectedValueOnce(new Error('invalid_grant'));
    await user.type(
      screen.getByPlaceholderText('如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=...'),
      '4/bad-code'
    );
    await user.click(screen.getByRole('button', { name: '手动完成更新' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'invalid_grant' })
      );
    });

    // Shared drive role selectors, partial-success note rendering, and API error
    await user.selectOptions(screen.getByLabelText('执行管理员'), 'acc-admin');
    await user.selectOptions(screen.getByLabelText('设为角色'), 'writer');
    await user.click(screen.getByRole('button', { name: '全选' }));

    updateAccountDriveRolesMock.mockResolvedValueOnce({
      target_account_id: 'acc-1',
      target_email: 'owner@example.com',
      role: 'writer',
      results: [
        {
          drive_id: 'drv-1',
          drive_name: '影视共享盘 A',
          ok: true,
          action: 'updated',
          effective_role: 'writer',
          note: '权限生效可能延迟数秒',
          error: '',
        },
        {
          drive_id: 'drv-2',
          drive_name: '备份共享盘 B',
          ok: false,
          action: 'failed',
          effective_role: '',
          note: '',
          error: '403 forbidden',
        },
      ],
    });
    await user.click(screen.getByRole('button', { name: '应用到所选 (2)' }));

    await waitFor(() => {
      expect(screen.getByText('提示：权限生效可能延迟数秒')).toBeInTheDocument();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '共享盘角色调整完成：成功 1/2，详见下方逐盘结果',
      })
    );

    updateAccountDriveRolesMock.mockRejectedValueOnce(new Error('drive role rpc failed'));
    await user.click(screen.getByRole('button', { name: '应用到所选 (2)' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'drive role rpc failed' })
      );
    });
  });

  it('has no critical or serious accessibility violations', async () => {
    const { container } = renderModal();
    const results = await axe.run(container);
    const seriousOrCritical = results.violations.filter(
      (v) => v.impact === 'critical' || v.impact === 'serious'
    );
    expect(seriousOrCritical).toEqual([]);
  });
});
