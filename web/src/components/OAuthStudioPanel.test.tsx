import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeAccount, makeConfig, makeDrive, makePool } from '../test/fixtures';
import { Modal } from './ui/Modal';

describe('OAuthStudioPanel local lazy boundaries', () => {
  it('isolates sub-tab chunk failure inside LazyChunkBoundary, keeps UnderlineTabs interactive, and recovers on retry', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldFailPoolTab = true;

    try {
      vi.resetModules();
      vi.doMock('./AccountPoolTab', () => ({
        get AccountPoolTab() {
          if (shouldFailPoolTab) {
            throw new TypeError(
              'Failed to fetch dynamically imported module: AccountPoolTab-chunk.js'
            );
          }
          return function MockAccountPoolTab() {
            return <div data-testid="recovered-pool-tab">号池列表已恢复</div>;
          };
        },
      }));

      const [{ OAuthStudioPanel }, { ConfirmProvider }, { setAppDomainsStateForTest }] =
        await Promise.all([
          import('./OAuthStudioPanel'),
          import('./ui/ConfirmDialog'),
          import('../stores/appDomainsStore'),
        ]);

      setAppDomainsStateForTest({
        config: makeConfig(),
        accounts: [makeAccount({ id: 'acc-1', name: '主媒体库 OAuth-01' })],
        pools: [makePool({ id: 'pool-1', name: '主力池' })],
        accountHealth: [],
        drives: [makeDrive()],
      });

      render(
        <ConfirmProvider>
          <OAuthStudioPanel />
        </ConfirmProvider>
      );

      // Initial accounts list is rendered
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();

      // Switch to 号池与调度 sub-tab which rejects on first load
      await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent('号池与调度 加载失败');
      expect(alert).toHaveTextContent(
        'Failed to fetch dynamically imported module: AccountPoolTab-chunk.js'
      );

      // UnderlineTabs header remains interactive so user can switch back to accounts tab
      expect(screen.getByRole('tab', { name: /账号列表/ })).toBeInTheDocument();
      await user.click(screen.getByRole('tab', { name: /账号列表/ }));
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();
      expect(screen.queryByText('号池与调度 加载失败')).not.toBeInTheDocument();

      // Switch back to failed tab, then retry once network recovers
      await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
      expect(await screen.findByRole('alert')).toHaveTextContent('号池与调度 加载失败');

      shouldFailPoolTab = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-pool-tab')).toBeInTheDocument();
    } finally {
      vi.doUnmock('./AccountPoolTab');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });

  it('isolates EditAccountModal chunk failure inside LazyModalSlot while keeping account table and search filter intact', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldFailEditModal = true;

    try {
      vi.resetModules();
      vi.doMock('./accounts/modals/EditAccountModal', () => ({
        get EditAccountModal() {
          if (shouldFailEditModal) {
            throw new TypeError('Failed to fetch dynamically imported module: EditAccountModal.js');
          }
          return function MockEditAccountModal({
            open,
            account,
            onClose,
          }: {
            open: boolean;
            account: { name: string };
            onClose: () => void;
          }) {
            return (
              <Modal open={open} title={`编辑账号 - ${account.name}`} onClose={onClose}>
                <div data-testid="recovered-edit-modal">已加载编辑弹窗</div>
              </Modal>
            );
          };
        },
      }));

      const [{ OAuthStudioPanel }, { ConfirmProvider }, { setAppDomainsStateForTest }] =
        await Promise.all([
          import('./OAuthStudioPanel'),
          import('./ui/ConfirmDialog'),
          import('../stores/appDomainsStore'),
        ]);

      setAppDomainsStateForTest({
        config: makeConfig(),
        accounts: [
          makeAccount({
            id: 'acc-1',
            name: '主媒体库 OAuth-01',
            email: 'media.primary@gmail.com',
          }),
        ],
        pools: [],
        accountHealth: [],
        drives: [],
      });

      render(
        <ConfirmProvider>
          <OAuthStudioPanel />
        </ConfirmProvider>
      );

      // Type a filter query in the parent table before opening the modal
      const searchInput = screen.getByPlaceholderText(/搜索/);
      await user.type(searchInput, 'media.primary');
      expect(searchInput).toHaveValue('media.primary');
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();

      // Open EditAccountModal -> chunk fails locally
      await user.click(screen.getByRole('button', { name: /编辑/ }));
      expect(await screen.findByRole('dialog', { name: '编辑账号 加载失败' })).toBeInTheDocument();
      expect(screen.getByRole('alert')).toHaveTextContent(
        'Failed to fetch dynamically imported module: EditAccountModal.js'
      );

      // Retry recovers modal cleanly
      shouldFailEditModal = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-edit-modal')).toBeInTheDocument();

      // Close modal -> underlying table and filter query remained intact
      await user.keyboard('{Escape}');
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(searchInput).toHaveValue('media.primary');
      expect(screen.getByText('主媒体库 OAuth-01')).toBeInTheDocument();
    } finally {
      vi.doUnmock('./accounts/modals/EditAccountModal');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });

  it('preserves AddAccountModal OAuth draft, custom redirect URI, and state across close and reopen', async () => {
    const user = userEvent.setup();
    const { installFetchRouter } = await import('../test/fixtures');
    const calls = installFetchRouter({
      'GET /api/config': () => makeConfig(),
      'GET /api/accounts': () => [],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/oauth/url': () => ({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=add-state-99',
        state: 'add-state-99',
      }),
      'POST /api/oauth/exchange': () =>
        makeAccount({ id: 'acc-new', name: 'Desktop OAuth', email: 'desk@example.com' }),
    });
    const [
      { OAuthStudioPanel },
      { ConfirmProvider },
      { TooltipProvider },
      { setAppDomainsStateForTest },
    ] = await Promise.all([
      import('./OAuthStudioPanel'),
      import('./ui/ConfirmDialog'),
      import('./ui/Tooltip'),
      import('../stores/appDomainsStore'),
    ]);

    setAppDomainsStateForTest({
      config: makeConfig({
        oauth_draft: {
          account_remark: '',
          client_id: 'saved-client-id',
          client_secret: '',
          redirect_uri: 'http://localhost:8686/api/oauth/callback',
          scope_mode: 'readonly',
        },
      }),
      accounts: [],
      pools: [],
      accountHealth: [],
      drives: [],
    });

    render(
      <ConfirmProvider>
        <TooltipProvider>
          <OAuthStudioPanel />
        </TooltipProvider>
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /添加 OAuth 账号/ }));
    expect(await screen.findByText('添加 Google 账号凭证')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '桌面端 (127.0.0.1)' }));
    await user.click(screen.getByRole('button', { name: '读写与共享盘管理' }));
    await user.click(screen.getByRole('button', { name: /打开 Google 授权页/ }));
    expect(calls.some((c) => c.url === '/api/oauth/url')).toBe(true);

    // Close and reopen AddAccountModal
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: /添加 OAuth 账号/ }));

    const redirectInput = await screen.findByLabelText<HTMLInputElement>(/Redirect URI/, {
      selector: 'input',
    });
    expect(redirectInput.value).toBe('http://127.0.0.1:53682/');

    await user.type(screen.getByPlaceholderText(/粘贴回调 URL/), '4/0Araw-code-after-reopen');
    await user.click(screen.getByRole('button', { name: '换取 Token' }));

    const exchangeCall = calls.find((c) => c.url === '/api/oauth/exchange');
    expect(exchangeCall?.body.code_or_url).toBe('4/0Araw-code-after-reopen');
    expect(exchangeCall?.body.state).toBe('add-state-99');
    expect(exchangeCall?.body.draft?.redirect_uri).toBe('http://127.0.0.1:53682/');
  });

  it('preserves EditAccountModal reauth session across close/reopen and resolves live account updates by ID', async () => {
    const user = userEvent.setup();
    const { installFetchRouter } = await import('../test/fixtures');
    const initialAccount = makeAccount({
      id: 'acc-1',
      name: '主媒体库 OAuth-01',
      read_only_lock: true,
      oauth_scopes: 'https://www.googleapis.com/auth/drive.readonly',
    });
    const calls = installFetchRouter({
      'GET /api/config': () => makeConfig(),
      'GET /api/accounts': () => [initialAccount],
      'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
      'GET /api/drives': () => [],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/accounts': () => makeAccount({ id: 'acc-1', read_only_lock: true }),
      'POST /api/oauth/url': () => ({
        url: 'https://accounts.google.com/o/oauth2/v2/auth?state=edit-state-42',
        state: 'edit-state-42',
      }),
      'POST /api/oauth/exchange': () =>
        makeAccount({
          id: 'acc-1',
          name: '主媒体库 OAuth-01',
          read_only_lock: false,
          oauth_scopes: 'https://www.googleapis.com/auth/drive',
        }),
    });
    const [
      { OAuthStudioPanel },
      { ConfirmProvider },
      { TooltipProvider },
      { setAppDomainsStateForTest },
    ] = await Promise.all([
      import('./OAuthStudioPanel'),
      import('./ui/ConfirmDialog'),
      import('./ui/Tooltip'),
      import('../stores/appDomainsStore'),
    ]);

    setAppDomainsStateForTest({
      config: makeConfig(),
      accounts: [initialAccount],
      pools: [],
      accountHealth: [],
      drives: [],
    });
    render(
      <ConfirmProvider>
        <TooltipProvider>
          <OAuthStudioPanel />
        </TooltipProvider>
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /编辑/ }));
    expect(await screen.findByText('编辑账号 - 主媒体库 OAuth-01')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '读写与共享盘管理' }));
    await user.click(
      screen.getByRole('button', { name: /桌面端 \/ rclone 客户端（localhost 回调）/ })
    );
    await user.click(screen.getByRole('button', { name: 'rclone 本地回调' }));
    await user.click(screen.getByRole('button', { name: '保存并生成授权链接' }));
    expect(
      await screen.findByText('重新授权链接已生成（完成后将自动原位更新当前账号）')
    ).toBeInTheDocument();

    // Close and reopen EditAccountModal -> custom URI, reauthUrl, advanced section, and state restore
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: /编辑/ }));
    expect(await screen.findByDisplayValue('http://127.0.0.1:53682/')).toBeInTheDocument();
    expect(
      screen.getByText('重新授权链接已生成（完成后将自动原位更新当前账号）')
    ).toBeInTheDocument();

    // Live account update from parent propagates into open EditAccountModal
    const unlockedAccount = makeAccount({
      id: 'acc-1',
      name: '主媒体库 OAuth-01',
      read_only_lock: false,
      oauth_scopes: 'https://www.googleapis.com/auth/drive',
    });
    act(() => {
      setAppDomainsStateForTest({
        accounts: [unlockedAccount],
      });
    });

    const roSwitch = screen.getByRole('switch', { name: /^只读保护/ });
    expect(roSwitch).toHaveAttribute('aria-checked', 'false');
    expect(calls.some((c) => c.url === '/api/oauth/url')).toBe(true);
  });

  it('returns null when config is absent and toggles header actions by section tab and account count', async () => {
    const user = userEvent.setup();
    const [{ OAuthStudioPanel }, { ConfirmProvider }, { setAppDomainsStateForTest }] =
      await Promise.all([
        import('./OAuthStudioPanel'),
        import('./ui/ConfirmDialog'),
        import('../stores/appDomainsStore'),
      ]);

    setAppDomainsStateForTest({
      config: null,
      accounts: [],
      pools: [],
      accountHealth: [],
      drives: [],
    });

    const { container, rerender } = render(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );
    expect(container.firstChild).toBeNull();

    act(() => {
      setAppDomainsStateForTest({
        config: makeConfig(),
        accounts: [],
        pools: [],
        accountHealth: [],
        drives: [],
      });
    });
    rerender(
      <ConfirmProvider>
        <OAuthStudioPanel />
      </ConfirmProvider>
    );

    expect(screen.getByRole('button', { name: /检测无效账号/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /添加 OAuth 账号/ })).toBeEnabled();

    await user.click(screen.getByRole('tab', { name: /号池与调度/ }));
    expect(screen.queryByRole('button', { name: /检测无效账号/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /添加 OAuth 账号/ })).not.toBeInTheDocument();
    // Await lazy AccountPoolTab and PoolListSection mount so vite-node finishes module execution
    // before worker V8 coverage collection records startOffset.
    expect(await screen.findByText('暂未配置号池分组')).toBeInTheDocument();
  });
});
