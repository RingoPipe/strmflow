import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import { App } from '../App';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { ConfirmProvider } from './ui/ConfirmDialog';
import { SystemSettingsPanel } from './system-settings';
import { NotifyPipelinesPanel } from './notify-pipelines';
import { StoragePanel } from './StoragePanel';
import { EmbyPluginPanel } from './EmbyPluginPanel';
import type { AppConfig } from '../types/config';
import {
  installFetchRouter,
  makeAccount,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
} from '../test/fixtures';

function buildAppRoutes(configOverride?: AppConfig) {
  let currentConfig =
    configOverride ??
    makeConfig({
      auth: { enabled: false, username: 'admin', password: '', api_token: '' },
    });
  return {
    'GET /api/overview': () => makeOverview(),
    'GET /api/config': () => currentConfig,
    'PUT /api/config': (req: { body: AppConfig }) => {
      currentConfig = req.body;
      return currentConfig;
    },
    'GET /api/accounts': () => [makeAccount()],
    'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
    'GET /api/drives': () => [makeDrive()],
    'GET /api/tasks': () => [makeTask()],
    'GET /api/approvals': () => [],
    'GET /api/logs': () => [],
    'GET /api/jobs/active': () => [],
    'GET /api/dashboard/media': () => ({
      emby_summaries: [],
      recent_added: [],
      recent_deleted: [],
      generated_at: '2026-01-01T00:00:00Z',
    }),
  };
}

describe('Config panels draft tracking, sticky bar, discard, and JSON backup restore', () => {
  afterEach(() => {
    window.history.replaceState({}, '', '/');
  });

  it('SystemSettingsPanel disables save when clean, shows sticky bar on edit, resets allowlistText on discard, and syncs on JSON backup restore', async () => {
    const user = userEvent.setup();
    const initialConfig = makeConfig({
      server: {
        ...makeConfig().server,
        block_private_outbound: true,
        outbound_allowlist: ['127.0.0.1', 'emby'],
      },
    });
    installFetchRouter({
      'PUT /api/config': (req: { body: AppConfig }) => structuredClone(req.body),
    });
    setAppDomainsStateForTest({ config: initialConfig });

    render(
      <ConfirmProvider>
        <SystemSettingsPanel />
      </ConfirmProvider>
    );

    // Clean state: header save button disabled, sticky bar hidden
    const headerSaveBtn = screen.getByRole('button', { name: /保存当前设置/ });
    expect(headerSaveBtn).toBeDisabled();
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();

    // Switch to network section and edit outbound allowlist
    await user.click(screen.getByRole('button', { name: /网络代理与限流/ }));
    const allowlistBox = screen.getByRole('textbox', { name: '出站内网白名单' });
    expect(allowlistBox).toHaveValue('127.0.0.1\nemby');

    await user.clear(allowlistBox);
    await user.type(allowlistBox, '10.0.0.1\n192.168.1.0/24');

    // Dirty state: header save enabled, sticky bar visible, beforeunload active
    expect(headerSaveBtn).toBeEnabled();
    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(within(stickyBar).getByText('当前页面有未保存的修改')).toBeInTheDocument();

    const unloadEvent = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(unloadEvent);
    expect(unloadEvent.defaultPrevented).toBe(true);

    // Clicking 放弃修改 restores both draft and allowlistText and hides sticky bar
    await user.click(within(stickyBar).getByRole('button', { name: '放弃修改' }));
    expect(allowlistBox).toHaveValue('127.0.0.1\nemby');
    expect(headerSaveBtn).toBeDisabled();
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();

    const cleanUnloadEvent = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(cleanUnloadEvent);
    expect(cleanUnloadEvent.defaultPrevented).toBe(false);

    // JSON backup restore updates both draft and allowlistText from saved response
    await user.click(screen.getByRole('button', { name: /配置备份与恢复/ }));
    const restoredConfig = makeConfig({
      auth: { ...initialConfig.auth, username: 'restored_ops' },
      server: {
        ...initialConfig.server,
        block_private_outbound: true,
        outbound_allowlist: ['172.16.0.0/12', 'plex'],
      },
    });
    const fileInput = document.querySelector<HTMLInputElement>('input[type="file"]');
    expect(fileInput).not.toBeNull();
    const file = new File([JSON.stringify(restoredConfig)], 'backup.json', {
      type: 'application/json',
    });
    await user.upload(fileInput!, file);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '配置已恢复' })
      );
    });

    // Verify restored draft & allowlistText are synced and clean
    await user.click(screen.getByRole('button', { name: /常规与访问鉴权/ }));
    expect(screen.getByLabelText('管理员账号')).toHaveValue('restored_ops');
    await user.click(screen.getByRole('button', { name: /网络代理与限流/ }));
    expect(screen.getByRole('textbox', { name: '出站内网白名单' })).toHaveValue(
      '172.16.0.0/12\nplex'
    );
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();
  });

  it('NotifyPipelinesPanel, StoragePanel (shared_regex), and EmbyPluginPanel (webhook) track dirty state and discard cleanly', async () => {
    const user = userEvent.setup();
    const cfg = makeConfig();
    setAppDomainsStateForTest({ config: cfg, tasks: [] });

    // NotifyPipelinesPanel dirty tracking and discard
    const notifyView = render(
      <ConfirmProvider>
        <NotifyPipelinesPanel />
      </ConfirmProvider>
    );
    const notifySaveBtn = screen.getByRole('button', { name: /保存配置/ });
    expect(notifySaveBtn).toBeDisabled();
    const chatIdInput = await screen.findByRole('textbox', { name: /Chat ID/ }, { timeout: 5000 });
    await user.type(chatIdInput, '-100999');
    expect(notifySaveBtn).toBeEnabled();
    const notifyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(notifyBar).getByRole('button', { name: '放弃修改' }));
    expect(chatIdInput).toHaveValue('');
    expect(notifySaveBtn).toBeDisabled();
    notifyView.unmount();

    // StoragePanel (shared_regex) dirty tracking and discard
    const storageView = render(
      <ConfirmProvider>
        <StoragePanel />
      </ConfirmProvider>
    );
    await user.click(screen.getByRole('tab', { name: /Rclone 全局正则映射/ }));
    const storageSaveBtn = screen.getByRole('button', { name: /保存规则/ });
    expect(storageSaveBtn).toBeDisabled();
    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));
    expect(storageSaveBtn).toBeEnabled();
    const storageBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(storageBar).getByRole('button', { name: '放弃修改' }));
    expect(storageSaveBtn).toBeDisabled();
    storageView.unmount();

    // EmbyPluginPanel (webhook) dirty tracking and discard
    const embyView = render(
      <ConfirmProvider>
        <EmbyPluginPanel />
      </ConfirmProvider>
    );
    await user.click(screen.getByRole('tab', { name: /Webhook 回调与同步删除/ }));
    const embySaveBtn = screen.getByRole('button', { name: /保存配置/ });
    expect(embySaveBtn).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '重置密钥' }));
    expect(embySaveBtn).toBeEnabled();
    const embyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(embyBar).getByRole('button', { name: '放弃修改' }));
    expect(embySaveBtn).toBeDisabled();
    embyView.unmount();
  });

  it('guards sidebar tab switches, browser Back navigation, and beforeunload when SystemSettingsPanel is dirty', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    installFetchRouter(buildAppRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Navigate to System Settings
    const settingsNavBtn = await screen.findByRole(
      'button',
      { name: /系统设置/ },
      { timeout: 5000 }
    );
    await user.click(settingsNavBtn);

    const adminInput = await screen.findByLabelText('管理员账号', {}, { timeout: 5000 });
    await user.clear(adminInput);
    await user.type(adminInput, 'admin_ops');

    // Sidebar amber dot & sticky bar appear, beforeunload prevents unload
    expect(screen.getByTestId('sidebar-unsaved-dot')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    const dirtyUnload = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(dirtyUnload);
    expect(dirtyUnload.defaultPrevented).toBe(true);

    // Attempt sidebar tab switch -> ConfirmDialog appears
    await user.click(screen.getByRole('button', { name: /仪表盘/ }));
    expect(await screen.findByText('离开当前页面？')).toBeInTheDocument();
    expect(
      screen.getByText('系统设置中有未保存的修改。如果现在切换页面，这些修改将会丢失。')
    ).toBeInTheDocument();

    // Cancel -> stays on System Settings with edits intact
    await user.click(screen.getByRole('button', { name: '留在当前页' }));
    expect(screen.getByLabelText('管理员账号')).toHaveValue('admin_ops');
    expect(window.location.pathname).toBe('/settings');

    // Simulate browser Back button (popstate to '/') -> ConfirmDialog appears
    window.history.replaceState({}, '', '/');
    fireEvent(window, new PopStateEvent('popstate'));
    expect(await screen.findByText('离开当前页面？')).toBeInTheDocument();

    // Cancel browser Back -> restores URL back to /settings and keeps edits
    await user.click(screen.getByRole('button', { name: '留在当前页' }));
    await waitFor(() => {
      expect(window.location.pathname).toBe('/settings');
    });
    expect(screen.getByLabelText('管理员账号')).toHaveValue('admin_ops');

    // Confirm sidebar leave -> navigates to Dashboard and removes beforeunload listener
    await user.click(screen.getByRole('button', { name: /仪表盘/ }));
    await user.click(await screen.findByRole('button', { name: '放弃修改并离开' }));
    await waitFor(() => {
      expect(screen.queryByLabelText('管理员账号')).not.toBeInTheDocument();
    });

    const cleanUnload = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(cleanUnload);
    expect(cleanUnload.defaultPrevented).toBe(false);
  });

  it('allows clean-state tab switches without prompt and confirms popstate leave on dirty StoragePanel', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    installFetchRouter(buildAppRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Clean-state switch to StoragePanel produces no dialog and no beforeunload block
    await user.click(await screen.findByRole('button', { name: /挂载与缓存/ }, { timeout: 5000 }));
    expect(
      await screen.findByRole('tab', { name: /Rclone 全局正则映射/ }, { timeout: 5000 })
    ).toBeInTheDocument();
    expect(screen.queryByText('离开当前页面？')).not.toBeInTheDocument();
    expect(screen.queryByTestId('sidebar-unsaved-dot')).not.toBeInTheDocument();

    // Dirty shared regex rules inside StoragePanel
    await user.click(screen.getByRole('tab', { name: /Rclone 全局正则映射/ }));
    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));
    expect(screen.getByTestId('sidebar-unsaved-dot')).toBeInTheDocument();

    // Browser Back (popstate) prompts and confirming navigates away cleanly
    window.history.replaceState({}, '', '/');
    fireEvent(window, new PopStateEvent('popstate'));
    expect(await screen.findByText('离开当前页面？')).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: '放弃修改并离开' }));

    await waitFor(() => {
      expect(screen.queryByTestId('sidebar-unsaved-dot')).not.toBeInTheDocument();
    });
    const afterLeaveUnload = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(afterLeaveUnload);
    expect(afterLeaveUnload.defaultPrevented).toBe(false);
  });

  it('rejects malformed JSON backup without corrupting draft and clears dirty state after successful save', async () => {
    const user = userEvent.setup();
    const initialConfig = makeConfig({
      auth: { enabled: false, username: 'ops_initial', password: '', api_token: '' },
    });
    const calls = installFetchRouter({
      'GET /api/overview': () => makeOverview(),
      'PUT /api/config': (req: { body: AppConfig }) => structuredClone(req.body),
    });
    setAppDomainsStateForTest({ config: initialConfig });

    render(
      <ConfirmProvider>
        <SystemSettingsPanel />
      </ConfirmProvider>
    );

    // Upload malformed JSON backup -> shows error toast and keeps draft clean
    await user.click(screen.getByRole('button', { name: /配置备份与恢复/ }));
    const fileInput = document.querySelector<HTMLInputElement>('input[type="file"]');
    expect(fileInput).not.toBeNull();
    const badFile = new File(['{not-valid-json'], 'broken.json', { type: 'application/json' });
    await user.upload(fileInput!, badFile);

    await waitFor(() => {
      expect(getToasts().some((t) => t.type === 'error')).toBe(true);
    });
    expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/config')).toBe(false);

    // Edit admin username and save -> clears dirty state and beforeunload guard
    await user.click(screen.getByRole('button', { name: /常规与访问鉴权/ }));
    const adminInput = screen.getByLabelText('管理员账号');
    expect(adminInput).toHaveValue('ops_initial');
    await user.clear(adminInput);
    await user.type(adminInput, 'ops_saved');

    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存/ }));

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/config')).toBe(true);
      expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '系统设置已保存' })
      );
    });
    const savedUnload = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(savedUnload);
    expect(savedUnload.defaultPrevented).toBe(false);
  });
});
