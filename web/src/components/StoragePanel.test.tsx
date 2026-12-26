import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { StoragePanel } from './StoragePanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import type { AlistTarget, AppConfig, CloudStatusRule, RcloneTarget } from '../types/config';
import type { SyncTask } from '../types/tasks';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeOverview,
  makeTask,
} from '../test/fixtures';

function makeRclone(overrides: Partial<RcloneTarget> = {}): RcloneTarget {
  return {
    id: 'rc-1',
    name: 'Main Rclone',
    enabled: true,
    host: 'http://127.0.0.1:5572',
    endpoint: '/vfs/refresh',
    username: 'admin',
    password: '',
    timeout_seconds: 60,
    wait_sync: true,
    mappings: [{ from_prefix: '/gd', to_prefix: '/mnt/gd' }],
    regex_mappings: [],
    ...overrides,
  };
}

function makeAlist(overrides: Partial<AlistTarget> = {}): AlistTarget {
  return {
    id: 'al-1',
    name: 'Main Alist',
    enabled: true,
    host: 'http://127.0.0.1:5244',
    token: '',
    timeout_seconds: 60,
    mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

function makeMountCheck(overrides: Partial<CloudStatusRule> = {}): CloudStatusRule {
  return {
    id: 'mnt-1',
    name: 'GD Mount Check',
    enabled: true,
    sign_file: '/mnt/rclone/gd/.mount_ok',
    sign_file_url: 'http://127.0.0.1:5244/api/public/settings',
    ...overrides,
  };
}

function renderStoragePanel(options?: {
  config?: AppConfig;
  tasks?: SyncTask[];
  onSaveConfig?: (next: AppConfig) => Promise<void>;
}) {
  const initialConfig = options?.config ?? makeConfig();
  const tasks = options?.tasks ?? [];
  const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(
    options?.onSaveConfig ?? (async () => {})
  );

  setAppDomainsStateForTest({ config: initialConfig, tasks });
  vi.spyOn(authApi, 'saveConfig').mockImplementation(async (next) => {
    await onSaveConfig(next);
    return structuredClone(next);
  });
  vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());

  const view = render(
    <ConfirmProvider>
      <StoragePanel />
    </ConfirmProvider>
  );
  return { ...view, onSaveConfig };
}

describe('StoragePanel', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });
  it('manages Rclone targets: empty state, create/edit with clear_password, test connection, and confirmed delete', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/test/rclone': () => ({ message: 'Rclone RC 连接正常' }),
    });

    const { onSaveConfig } = renderStoragePanel({
      config: makeConfig({ rclone_targets: [] }),
    });

    expect(screen.getByText('暂无 Rclone RC 实例')).toBeInTheDocument();

    // Add Rclone instance
    await user.click(screen.getByRole('button', { name: /添加 Rclone/ }));
    const addDialog = await screen.findByRole('dialog', { name: '添加 Rclone 实例' });
    const nameInput = within(addDialog).getByLabelText(/实例名称/);
    await user.clear(nameInput);
    await user.type(nameInput, 'Edge Rclone');

    // Test connection from modal
    await user.click(within(addDialog).getByRole('button', { name: '测试连接' }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].url).toBe('/api/test/rclone');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Rclone RC 连接正常' })
    );

    // Save new Rclone instance
    await user.click(within(addDialog).getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: 'Rclone 实例已保存' })
      );
    });
    expect(await screen.findByText('Edge Rclone')).toBeInTheDocument();

    // Edit Rclone instance and toggle clear_password
    await user.click(screen.getByRole('button', { name: '编辑' }));
    const editDialog = await screen.findByRole('dialog', { name: '编辑 Rclone 实例' });
    await user.click(within(editDialog).getByRole('button', { name: '清除密码' }));
    expect(within(editDialog).getByRole('button', { name: '取消清除' })).toBeInTheDocument();
    await user.click(within(editDialog).getByRole('button', { name: '保存' }));

    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });
    const updatedCfg = onSaveConfig.mock.calls[1][0];
    expect(updatedCfg.rclone_targets[0].clear_password).toBe(true);

    // Destructive delete: cancel then confirm
    const deleteBtn = screen.getByRole('button', { name: '删除 Rclone Edge Rclone' });
    await user.click(deleteBtn);
    expect(await screen.findByText('删除 Rclone「Edge Rclone」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByText('Edge Rclone')).toBeInTheDocument();

    await user.click(deleteBtn);
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByText('暂无 Rclone RC 实例')).toBeInTheDocument();
    });
  });

  it('edits shared Rclone regex rules, previews matches, and saves changes', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/test/regex-preview': () => ({
        output_path: '/gd2/动漫/S01E01.mkv',
        matched: true,
      }),
    });

    const { onSaveConfig } = renderStoragePanel();

    await user.click(screen.getByRole('tab', { name: /Rclone 全局正则映射/ }));

    const saveBtn = screen.getByRole('button', { name: /保存规则/ });
    expect(saveBtn).toBeDisabled();

    // Add a regex rule and fill fields using accessible aria-labels
    await user.click(screen.getByRole('button', { name: /添加正则规则/ }));
    await user.type(screen.getByLabelText('正则表达式 1'), '^/my-drive/(.*)$');
    await user.type(screen.getByLabelText('替换值 1'), '/gd2/$1');

    // Preview regex match
    await user.click(screen.getByRole('button', { name: /测试匹配/ }));
    expect(await screen.findByText('[命中]')).toBeInTheDocument();
    expect(screen.getByText('/gd2/动漫/S01E01.mkv')).toBeInTheDocument();
    expect(calls[0].url).toBe('/api/test/regex-preview');

    // Save rules
    expect(saveBtn).toBeEnabled();
    await user.click(saveBtn);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '共享正则已保存' })
    );
    expect(saveBtn).toBeDisabled();
  });

  it('manages Alist targets: test error handling, toggle switch, add modal, and confirmed delete', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/test/alist': () => jsonResponse({ error: 'Alist Token 无效' }, 400),
    });

    const { onSaveConfig } = renderStoragePanel({
      config: makeConfig({ alist_targets: [makeAlist()] }),
    });

    await user.click(screen.getByRole('tab', { name: /Alist 实例/ }));
    expect(screen.getByText('Main Alist')).toBeInTheDocument();

    // Test connection error feedback
    await user.click(screen.getByRole('button', { name: '测试' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'Alist Token 无效' })
      );
    });

    // Toggle Alist switch via accessible aria-label
    const toggle = screen.getByRole('switch', { name: '启用 Alist Main Alist' });
    await user.click(toggle);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });

    // Delete Alist with confirmation
    await user.click(screen.getByRole('button', { name: '删除 Alist Main Alist' }));
    expect(await screen.findByText('删除 Alist「Main Alist」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByText('暂无 Alist 实例')).toBeInTheDocument();
    });
  });

  it('manages mount check groups: empty state, add modal, probe test, toggle, and delete', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/test/mount-check': () => ({ message: '挂载探活通过' }),
    });

    const { onSaveConfig } = renderStoragePanel({
      config: makeConfig({ mount_checks: [] }),
    });

    await user.click(screen.getByRole('tab', { name: /掉盘检测/ }));
    expect(screen.getByText('暂无掉盘检测配置组')).toBeInTheDocument();

    // Add mount check rule
    await user.click(screen.getByRole('button', { name: /添加检测组/ }));
    const dialog = await screen.findByRole('dialog', { name: '添加掉盘检测组' });
    const nameInput = within(dialog).getByLabelText(/配置组名称/);
    await user.clear(nameInput);
    await user.type(nameInput, 'Primary Mount');
    await user.type(within(dialog).getByLabelText('本地标志文件'), '/mnt/gd/.ok');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '掉盘检测规则已保存' })
      );
    });
    expect(await screen.findByText('Primary Mount')).toBeInTheDocument();

    // Run mount probe test
    await user.click(screen.getByRole('button', { name: '探活测试' }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].url).toBe('/api/test/mount-check');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '挂载探活通过' })
    );

    // Toggle switch and delete
    await user.click(screen.getByRole('switch', { name: '启用掉盘检测 Primary Mount' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });

    await user.click(screen.getByRole('button', { name: '删除掉盘检测 Primary Mount' }));
    expect(await screen.findByText('删除掉盘检测「Primary Mount」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByText('Primary Mount')).toBeInTheDocument();
    expect(onSaveConfig).toHaveBeenCalledTimes(2);

    await user.click(screen.getByRole('button', { name: '删除掉盘检测 Primary Mount' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByText('暂无掉盘检测配置组')).toBeInTheDocument();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(3);
  });

  it('renders populated Rclone and mount check rows with expected accessibility roles', () => {
    renderStoragePanel({
      config: makeConfig({
        rclone_targets: [makeRclone()],
        mount_checks: [makeMountCheck()],
      }),
    });

    expect(screen.getByRole('tablist')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Rclone 实例/ })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getByRole('switch', { name: '启用 Rclone Main Rclone' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '删除 Rclone Main Rclone' })).toBeInTheDocument();
  });

  it('blocks deleting bound mount-check rules and confirms before disabling bound rules', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderStoragePanel({
      config: makeConfig({ mount_checks: [makeMountCheck({ id: 'mnt-1', name: 'GD Guard' })] }),
      tasks: [makeTask({ id: 'task-1', name: '4K 电影同步', mount_check_group_id: 'mnt-1' })],
    });

    await user.click(screen.getByRole('tab', { name: /掉盘检测/ }));

    // Delete is blocked and shows bound task name without saving.
    await user.click(screen.getByRole('button', { name: '删除掉盘检测 GD Guard' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('4K 电影同步') })
    );
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Disabling opens confirmation listing affected tasks.
    await user.click(screen.getByRole('switch', { name: '启用掉盘检测 GD Guard' }));
    expect(await screen.findByText(/4K 电影同步/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onSaveConfig).not.toHaveBeenCalled();

    await user.click(screen.getByRole('switch', { name: '启用掉盘检测 GD Guard' }));
    await user.click(await screen.findByRole('button', { name: '确认禁用' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
  });

  it('renders nothing when app config is not loaded and refreshes all Rclone targets from header', async () => {
    const user = userEvent.setup();
    setAppDomainsStateForTest({ config: null, tasks: [] });
    const { container, unmount } = render(
      <ConfirmProvider>
        <StoragePanel />
      </ConfirmProvider>
    );
    expect(container).toBeEmptyDOMElement();
    unmount();

    const calls = installFetchRouter({
      'POST /api/actions/rclone-full-refresh': () => ({ results: ['Main Rclone: OK'] }),
    });
    renderStoragePanel({
      config: makeConfig({ rclone_targets: [makeRclone()] }),
    });

    await user.click(screen.getByRole('button', { name: /刷新 Rclone 缓存/ }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].url).toBe('/api/actions/rclone-full-refresh');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Main Rclone: OK' })
    );
  });
});
