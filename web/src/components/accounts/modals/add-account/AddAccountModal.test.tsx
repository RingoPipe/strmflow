import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { openMock } from '../../../../test/setup';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeConfig,
} from '../../../../test/fixtures';
import { ConfirmProvider } from '../../../ui/ConfirmDialog';
import * as appDomainsStore from '../../../../stores/appDomainsStore';
import { getToasts } from '../../../../stores/toastStore';
import { AddAccountModal } from '../AddAccountModal';

function renderModal(overrides: Partial<React.ComponentProps<typeof AddAccountModal>> = {}) {
  const onClose = vi.fn();
  const onRefreshAll = vi
    .spyOn(appDomainsStore, 'refreshAccountsDomain')
    .mockResolvedValue(undefined);
  vi.spyOn(appDomainsStore, 'refreshConfig').mockResolvedValue(undefined);

  const view = render(
    <AddAccountModal config={makeConfig()} accounts={[]} onClose={onClose} {...overrides} />
  );

  return { ...view, onClose, onRefreshAll };
}

describe('AddAccountModal', () => {
  it('renders OAuth tab by default and hides reuse selector when no OAuth accounts exist', () => {
    const saOnly = makeAccount({
      id: 'sa-1',
      name: 'SA 01',
      auth_type: 'service_account',
    });
    renderModal({ accounts: [saOnly] });

    expect(screen.getByText('添加 Google 账号凭证')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Google OAuth 在线授权' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.queryByLabelText(/复用已有应用凭证/)).not.toBeInTheDocument();
    expect(screen.getByPlaceholderText('xxx.apps.googleusercontent.com')).toBeInTheDocument();
  });

  it('applies initialScopeMode preset, auto-selects existing OAuth account, and shows GcpApiEnableCard', () => {
    const oauthAcc = makeAccount({
      id: 'acc-oauth-1',
      name: 'Main Admin',
      email: 'main@example.com',
      auth_type: 'oauth',
    });
    renderModal({
      accounts: [oauthAcc],
      initialScopeMode: 'gcp_sa_builder',
    });

    const remarkInput = screen.getByLabelText('账号备注') as HTMLInputElement;
    expect(remarkInput.value).toBe('GCP SA 建号账号');

    const reuseSelect = screen.getByLabelText(/复用已有应用凭证/, {
      selector: 'select',
    }) as HTMLSelectElement;
    expect(reuseSelect.value).toBe('acc-oauth-1');
    expect(
      screen.getByPlaceholderText('留空将自动复用上方所选账号的 Client ID')
    ).toBeInTheDocument();
    expect(
      screen.getByPlaceholderText('留空将自动复用上方所选账号的 Client Secret')
    ).toBeInTheDocument();

    // Proactive GCP API enablement card appears when gcpSaBuilder is enabled
    expect(screen.getByText(/宿主 GCP 项目 API 检查/)).toBeInTheDocument();
  });

  it('switches Redirect URI using preset buttons', async () => {
    const user = userEvent.setup();
    renderModal();

    const redirectInput = screen.getByLabelText(/Redirect URI/, {
      selector: 'input',
    }) as HTMLInputElement;
    await user.click(screen.getByRole('button', { name: '桌面端 (127.0.0.1)' }));
    expect(redirectInput.value).toBe('http://127.0.0.1:53682/');

    await user.click(screen.getByRole('button', { name: '当前域名' }));
    expect(redirectInput.value).toBe(`${window.location.origin}/api/oauth/callback`);
  });

  it('validates empty OAuth scopes and blocks generating authorization URL', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({});
    renderModal();

    await user.click(screen.getByRole('button', { name: '不申请 Drive' }));
    expect(screen.getByText('请至少选择一项授权权限后再点击生成授权链接。')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /打开 Google 授权页/ }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请至少选择一项 OAuth 授权权限' })
    );
    expect(calls).toHaveLength(0);
    expect(openMock).not.toHaveBeenCalled();
  });

  it('generates OAuth URL with combined scopes and exchanges callback code', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/oauth/url': () => ({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=xyz',
        state: 'xyz',
      }),
      'POST /api/oauth/exchange': () =>
        makeAccount({ id: 'acc-2', name: 'Bound Acc', email: 'bound@example.com' }),
    });
    const { onClose, onRefreshAll } = renderModal();

    // Fill required OAuth client credentials
    await user.type(screen.getByPlaceholderText('xxx.apps.googleusercontent.com'), 'client-id-123');
    await user.type(screen.getByLabelText(/Client Secret/), 'client-secret-456');

    // Switch Drive scope to readwrite and enable Org Group Admin switch
    await user.click(screen.getByRole('button', { name: '读写与共享盘管理' }));
    const switches = screen.getAllByRole('switch');
    // switches[0] = GCP SA Builder, switches[1] = Org Group Admin
    await user.click(switches[1]);

    await user.click(screen.getByRole('button', { name: /打开 Google 授权页/ }));
    await waitFor(() => {
      const urlCall = calls.find((c) => c.url === '/api/oauth/url');
      expect(urlCall).toBeDefined();
      expect(urlCall?.body.scope_mode).toBe('full_admin_all');
      expect(urlCall?.body.custom_scopes).toEqual([
        'https://www.googleapis.com/auth/drive',
        'https://www.googleapis.com/auth/admin.directory.group',
        'https://www.googleapis.com/auth/apps.groups.settings',
        'https://www.googleapis.com/auth/cloud-identity.groups',
      ]);
    });
    expect(openMock).toHaveBeenCalledWith(
      'https://accounts.google.com/o/oauth2/v2/auth?state=xyz',
      '_blank',
      'noopener,noreferrer'
    );
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已打开 Google 授权窗口' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);

    // Empty callback URL validation
    await user.click(screen.getByRole('button', { name: '换取 Token' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请粘贴回调 URL 或授权码' })
    );

    // Valid callback URL exchange
    await user.type(
      screen.getByPlaceholderText(/粘贴回调 URL/),
      '  http://127.0.0.1:53682/?code=4/validcode  '
    );
    await user.click(screen.getByRole('button', { name: '换取 Token' }));

    await waitFor(() => {
      const exCall = calls.find((c) => c.url === '/api/oauth/exchange');
      expect(exCall?.body.code_or_url).toBe('http://127.0.0.1:53682/?code=4/validcode');
      expect(exCall?.body.state).toBe('xyz');
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已绑定账号 bound@example.com' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(2);
  });

  it('restores lifted oauthSession on remount and exchanges raw code with preserved state', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/oauth/exchange': () =>
        makeAccount({ id: 'acc-restored', name: 'Desktop Acc', email: 'desktop@example.com' }),
    });
    const onClearOAuthSession = vi.fn();

    const { onClose, onRefreshAll } = renderModal({
      oauthSession: {
        account_remark: 'Desktop Acc',
        reuse_account_id: '',
        redirect_uri: 'http://127.0.0.1:53682/',
        scope_mode: 'readwrite',
        perms: {
          driveScope: 'readwrite',
          gcpSaBuilder: false,
          orgGroupAdmin: false,
        },
        oauthState: 'state-from-prior-session',
        callbackUrlInput: '',
      },
      onClearOAuthSession,
    });

    const redirectInput = screen.getByLabelText(/Redirect URI/, {
      selector: 'input',
    }) as HTMLInputElement;
    expect(redirectInput.value).toBe('http://127.0.0.1:53682/');

    await user.type(screen.getByPlaceholderText(/粘贴回调 URL/), '4/0Araw-code-only');
    await user.click(screen.getByRole('button', { name: '换取 Token' }));

    await waitFor(() => {
      const exCall = calls.find((c) => c.url === '/api/oauth/exchange');
      expect(exCall?.body.code_or_url).toBe('4/0Araw-code-only');
      expect(exCall?.body.state).toBe('state-from-prior-session');
      expect(exCall?.body.draft?.redirect_uri).toBe('http://127.0.0.1:53682/');
    });
    expect(onClearOAuthSession).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('validates and imports rclone.conf with toggled options', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/accounts/import-rclone': () => ({ accounts_added: 1, drives_added: 2 }),
    });
    const { onClose, onRefreshAll } = renderModal();

    await user.click(screen.getByRole('tab', { name: '导入 rclone.conf' }));

    // Empty validation
    await user.click(screen.getByRole('button', { name: '解析并导入' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请粘贴 rclone.conf 内容' })
    );
    expect(calls).toHaveLength(0);

    // Fill conf and toggle both switches off
    fireEvent.change(screen.getByPlaceholderText(/\[gd\]/), {
      target: { value: '[media]\ntype = drive\ntoken = {"refresh_token":"rt"}' },
    });
    await user.click(screen.getByRole('switch', { name: '启用只读安全锁' }));
    await user.click(screen.getByRole('switch', { name: '自动添加配置的 team_drive' }));
    await user.click(screen.getByRole('button', { name: '解析并导入' }));

    await waitFor(() => {
      const rcCall = calls.find((c) => c.url === '/api/accounts/import-rclone');
      expect(rcCall?.body).toEqual({
        rclone_conf: '[media]\ntype = drive\ntoken = {"refresh_token":"rt"}',
        read_only_lock: false,
        auto_add_team_drives: false,
      });
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '导入账号 1 个，共享盘 2 个' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('validates and saves manual token account, and reports API errors', async () => {
    const user = userEvent.setup();
    let shouldFail = true;
    const calls = installFetchRouter({
      'POST /api/accounts': () => {
        if (shouldFail) {
          return jsonResponse({ error: 'invalid refresh token' }, 400);
        }
        return makeAccount({ id: 'acc-manual', name: 'Manual Acc' });
      },
    });
    const { onClose, onRefreshAll } = renderModal();

    await user.click(screen.getByRole('tab', { name: '手动录入 Token' }));

    // Empty validation
    await user.click(screen.getByRole('button', { name: '保存账号' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写完整字段' })
    );
    expect(calls).toHaveLength(0);

    // Fill all required fields and disable readonly lock
    await user.type(screen.getByLabelText(/备注名称/), 'Manual Acc');
    await user.type(screen.getByLabelText(/Client ID/), 'cid-manual');
    await user.type(screen.getByLabelText(/Client Secret/), 'sec-manual');
    await user.type(screen.getByLabelText(/Refresh Token/), 'rt-manual');
    await user.click(screen.getByRole('switch'));

    // First submission fails -> error notification, modal stays open
    await user.click(screen.getByRole('button', { name: '保存账号' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'error',
          text: expect.stringContaining('invalid refresh token'),
        })
      );
    });
    expect(onClose).not.toHaveBeenCalled();

    // Retry succeeds -> closes modal and refreshes
    shouldFail = false;
    await user.click(screen.getByRole('button', { name: '保存账号' }));
    await waitFor(() => {
      const saveCall = calls[calls.length - 1];
      expect(saveCall?.url).toBe('/api/accounts');
      expect(saveCall?.body).toEqual({
        name: 'Manual Acc',
        client_id: 'cid-manual',
        client_secret: 'sec-manual',
        refresh_token: 'rt-manual',
        read_only_lock: false,
      });
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '账号已保存' })
    );
    expect(onRefreshAll).toHaveBeenCalledTimes(1);
  });

  it('confirms before discarding edits across OAuth, Rclone, and Manual tabs and blocks close while busy', async () => {
    const user = userEvent.setup();
    let resolveManualSave!: (value: Response) => void;
    installFetchRouter({
      'POST /api/accounts': () =>
        new Promise<Response>((resolve) => {
          resolveManualSave = resolve;
        }),
    });

    const onClose = vi.fn();
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
    render(
      <ConfirmProvider>
        <AddAccountModal config={makeConfig()} accounts={[]} onClose={onClose} />
      </ConfirmProvider>
    );

    const remarkInput = screen.getByLabelText('账号备注');
    await user.type(remarkInput, ' Draft');
    await user.keyboard('{Escape}');
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('tab', { name: '导入 rclone.conf' }));
    fireEvent.change(screen.getByPlaceholderText(/\[gd\]/), {
      target: { value: '[gd]\ntype = drive' },
    });
    await user.click(screen.getByRole('button', { name: '关闭弹窗' }));
    expect(await screen.findByRole('heading', { name: '放弃未保存的修改？' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onClose).not.toHaveBeenCalled();

    await user.click(screen.getByRole('tab', { name: '手动录入 Token' }));
    await user.type(screen.getByLabelText(/备注名称/), 'Manual Acc');
    await user.type(screen.getByLabelText(/Client ID/), 'cid-manual');
    await user.type(screen.getByLabelText(/Client Secret/), 'sec-manual');
    await user.type(screen.getByLabelText(/Refresh Token/), 'rt-manual');
    await user.click(screen.getByRole('button', { name: '保存账号' }));

    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeDisabled();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('heading', { name: '放弃未保存的修改？' })).not.toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();

    resolveManualSave(jsonResponse(makeAccount({ id: 'acc-manual', name: 'Manual Acc' })));
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('exposes accessible names and descriptions for OAuthScopeSelector switches and passes axe', async () => {
    renderModal();

    const gcpSwitch = screen.getByRole('switch', { name: /GCP 自动建 SA 权限/ });
    expect(gcpSwitch).toHaveAccessibleDescription(/自动创建 GCP 项目/);

    const groupSwitch = screen.getByRole('switch', { name: /域名组织群组管理/ });
    expect(groupSwitch).toHaveAccessibleDescription(/仅 Cloud Identity \/ Workspace/);

    const results = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('prevents native OAuth form submission and surfaces rclone import API errors', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/accounts/import-rclone': () => jsonResponse({ error: 'invalid rclone conf' }, 400),
    });
    const { onClose } = renderModal();

    const oauthForm = screen.getByRole('dialog').querySelector('form');
    expect(oauthForm).not.toBeNull();
    const submitEvent = new Event('submit', { bubbles: true, cancelable: true });
    oauthForm?.dispatchEvent(submitEvent);
    expect(submitEvent.defaultPrevented).toBe(true);

    await user.click(screen.getByRole('tab', { name: '导入 rclone.conf' }));
    fireEvent.change(screen.getByPlaceholderText(/\[gd\]/), {
      target: { value: '[gd]\ntype = drive' },
    });
    await user.click(screen.getByRole('button', { name: '解析并导入' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'invalid rclone conf' })
      );
    });
    expect(screen.getByRole('alert')).toHaveTextContent('invalid rclone conf');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('scopes aria-busy per OAuth action button (oauth vs exchange)', async () => {
    const user = userEvent.setup();
    let resolveOAuthUrl!: (value: Response) => void;
    let resolveExchange!: (value: Response) => void;
    installFetchRouter({
      'POST /api/oauth/url': () =>
        new Promise<Response>((resolve) => {
          resolveOAuthUrl = resolve;
        }),
      'POST /api/oauth/exchange': () =>
        new Promise<Response>((resolve) => {
          resolveExchange = resolve;
        }),
    });
    renderModal();

    await user.type(screen.getByPlaceholderText('xxx.apps.googleusercontent.com'), 'cid-1');
    await user.type(screen.getByLabelText(/Client Secret/), 'csec-1');

    const openBtn = screen.getByRole('button', { name: /打开 Google 授权页/ });
    const exchangeBtn = screen.getByRole('button', { name: '换取 Token' });

    await user.click(openBtn);
    await waitFor(() => {
      expect(openBtn).toHaveAttribute('aria-busy', 'true');
    });
    expect(openBtn).toBeDisabled();
    expect(exchangeBtn).toBeDisabled();
    expect(exchangeBtn).not.toHaveAttribute('aria-busy');

    resolveOAuthUrl(
      jsonResponse({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=busy-test',
        state: 'busy-test',
      })
    );
    await waitFor(() => {
      expect(openBtn).not.toBeDisabled();
    });

    await user.type(screen.getByPlaceholderText(/粘贴回调 URL/), '4/test-code');
    await user.click(exchangeBtn);
    await waitFor(() => {
      expect(exchangeBtn).toHaveAttribute('aria-busy', 'true');
    });
    expect(openBtn).toBeDisabled();
    expect(exchangeBtn).toBeDisabled();
    expect(openBtn).not.toHaveAttribute('aria-busy');

    resolveExchange(
      jsonResponse(makeAccount({ id: 'acc-busy', name: 'Busy Acc', email: 'busy@example.com' }))
    );
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '已绑定账号 busy@example.com' })
      );
    });
  });
});
