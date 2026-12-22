import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { clearAllToasts, getToasts } from '../stores/toastStore';
import { SystemSettingsPanel } from './system-settings';
import { ConfirmProvider } from './ui/ConfirmDialog';
import type { AppConfig } from '../types/config';
import { installFetchRouter, makeConfig, makeOverview } from '../test/fixtures';

function renderSettings(options?: {
  config?: AppConfig;
  onSaveConfig?: (next: AppConfig, opts?: { restore?: boolean }) => Promise<void>;
}) {
  const initialConfig = options?.config ?? makeConfig();
  const onSaveConfig =
    options?.onSaveConfig ??
    vi.fn(async () => {
      // default no-op resolved save
    });

  setAppDomainsStateForTest({ config: initialConfig });
  vi.spyOn(authApi, 'saveConfig').mockImplementation(async (next, opts) => {
    await onSaveConfig(next, opts);
    return structuredClone(next);
  });
  vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());

  const view = render(
    <ConfirmProvider>
      <SystemSettingsPanel />
    </ConfirmProvider>
  );
  return { ...view, onSaveConfig };
}

describe('SystemSettingsPanel', () => {
  afterEach(() => {
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it('renders auth section, toggles domain restriction, regenerates API token, and saves changes', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderSettings();

    // Save button disabled initially
    const saveBtn = screen.getByRole('button', { name: /保存当前设置/ });
    expect(saveBtn).toBeDisabled();

    // Unimplemented built-in SSL controls are omitted
    expect(screen.queryByText('启用内置 SSL')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('SSL 证书路径')).not.toBeInTheDocument();

    const switches = screen.getAllByRole('switch');
    expect(switches).toHaveLength(2);
    // Switches in auth section: 登录密码鉴权 (0), 限制域名访问 (1)
    await user.click(switches[1]);

    // Regenerate API Bearer Token
    await user.click(screen.getByRole('button', { name: '重新生成' }));

    // Dirty indicator bar and enabled save button
    expect(saveBtn).toBeEnabled();
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    await user.click(saveBtn);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = (onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][0] as AppConfig;
    expect(saved.server.restrict_to_domain).toBe(true);
    expect(saved.auth.api_token.length).toBeGreaterThan(0);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '系统设置已保存' })
    );
    expect(saveBtn).toBeDisabled();
  });

  it('computes live Google Push callback URL and edits default sync rules', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderSettings();

    // Switch to Google Push webhook section
    await user.click(screen.getByRole('button', { name: /Google Push 监听/ }));
    const publicUrlInput = screen.getByLabelText('公网 HTTPS 域名');
    const pathInput = screen.getByLabelText('接收路径');
    const callbackInput = screen.getByLabelText('完整回调 URL');

    expect(callbackInput).toHaveAttribute('readonly');
    expect(callbackInput).toHaveValue('https://strm.example.com/gd-webhook');

    await user.clear(publicUrlInput);
    await user.type(publicUrlInput, 'https://media.example.org///');
    await user.clear(pathInput);
    await user.type(pathInput, '///hooks/gd');
    expect(callbackInput).toHaveValue('https://media.example.org/hooks/gd');

    // Switch to defaults section and change default STRM mode
    await user.click(screen.getByRole('button', { name: /默认同步规则/ }));
    await user.selectOptions(screen.getByLabelText('默认 STRM 模式'), 'local');
    await user.selectOptions(screen.getByLabelText('默认直链协议'), 'alist');

    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存当前设置/ }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = (onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][0] as AppConfig;
    expect(saved.server.public_url).toBe('https://media.example.org///');
    expect(saved.strm_defaults?.default_strm_mode).toBe('local');
    expect(saved.strm_defaults?.default_cloud_link_type).toBe('alist');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '系统设置已保存' })
    );
  });

  it('surfaces error feedback when saving config fails and keeps dirty state', async () => {
    const user = userEvent.setup();
    const failingSave = vi.fn().mockRejectedValue(new Error('保存超时'));
    renderSettings({ onSaveConfig: failingSave });

    const adminInput = screen.getByLabelText('管理员账号');
    await user.clear(adminInput);
    await user.type(adminInput, 'ops_admin');

    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存当前设置/ }));

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '保存超时' })
      );
    });
    // Still dirty so user does not lose edits
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();
  });

  it('blocks saving when admin username is empty or whitespace and shows an error toast', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderSettings();

    const adminInput = screen.getByLabelText('管理员账号');
    expect(adminInput).toBeRequired();

    await user.clear(adminInput);
    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存当前设置/ }));

    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '管理员账号不能为空' })
    );
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    clearAllToasts();
    await user.type(adminInput, '   ');
    await user.click(within(stickyBar).getByRole('button', { name: /保存当前设置/ }));

    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '管理员账号不能为空' })
    );
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();
  });

  it('guards destructive log cleanup with ConfirmDialog and calls clearFileLogs on confirm', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/logs/clear-files': () => ({ removed_files: 6 }),
    });

    renderSettings();

    await user.click(screen.getByRole('button', { name: /日志文件策略/ }));
    const clearBtn = screen.getByRole('button', { name: /立即清理日志文件/ });

    // Cancel first -> no API call
    await user.click(clearBtn);
    const cancelDialog = await screen.findByRole('dialog');
    expect(
      within(cancelDialog).getByText('确认删除日志目录下的全部历史日志文件？')
    ).toBeInTheDocument();
    await user.click(within(cancelDialog).getByRole('button', { name: '取消' }));
    expect(calls).toHaveLength(0);

    // Confirm -> POST /api/logs/clear-files
    await user.click(clearBtn);
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].method).toBe('POST');
    expect(calls[0].url).toBe('/api/logs/clear-files');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已删除 6 个日志文件' })
    );
  });

  it('reports error when importing malformed JSON backup and triggers download on export', async () => {
    const user = userEvent.setup();
    renderSettings();

    await user.click(screen.getByRole('button', { name: /配置备份与恢复/ }));

    // Save button is hidden on backup section
    expect(screen.queryByRole('button', { name: /保存当前设置/ })).not.toBeInTheDocument();

    // Export config triggers Blob URL creation and revocation
    const origCreateObjectURL = URL.createObjectURL;
    const origRevokeObjectURL = URL.revokeObjectURL;
    const createUrlMock = vi.fn(() => 'blob:mock-config');
    const revokeUrlMock = vi.fn();
    Object.defineProperty(URL, 'createObjectURL', {
      value: createUrlMock,
      configurable: true,
      writable: true,
    });
    Object.defineProperty(URL, 'revokeObjectURL', {
      value: revokeUrlMock,
      configurable: true,
      writable: true,
    });
    const anchorClickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, 'click')
      .mockImplementation(() => {});

    try {
      await user.click(screen.getByRole('button', { name: /导出 JSON 配置文件/ }));
      expect(createUrlMock).toHaveBeenCalledTimes(1);
      expect(anchorClickSpy).toHaveBeenCalledTimes(1);
      expect(revokeUrlMock).toHaveBeenCalledWith('blob:mock-config');
    } finally {
      Object.defineProperty(URL, 'createObjectURL', {
        value: origCreateObjectURL,
        configurable: true,
        writable: true,
      });
      Object.defineProperty(URL, 'revokeObjectURL', {
        value: origRevokeObjectURL,
        configurable: true,
        writable: true,
      });
      anchorClickSpy.mockRestore();
    }

    // Upload invalid JSON -> error toast
    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const badFile = new File(['{not valid json'], 'broken.json', { type: 'application/json' });
    await user.upload(fileInput, badFile);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: expect.any(String) })
      );
    });
  });

  it('passes restore option only for backup restore and omits it on normal settings save', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderSettings();

    // Normal settings save omits restore option
    const adminInput = screen.getByLabelText('管理员账号');
    await user.clear(adminInput);
    await user.type(adminInput, 'ops_user');
    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存当前设置/ }));

    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    expect((onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][1]).toBeUndefined();

    // Backup restore passes { restore: true }
    await user.click(screen.getByRole('button', { name: /配置备份与恢复/ }));
    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const restoredCfg = makeConfig({
      oauth_draft: {
        ...makeConfig().oauth_draft,
        account_remark: 'Restored OAuth Draft',
      },
    });
    const backupFile = new File([JSON.stringify(restoredCfg)], 'backup.json', {
      type: 'application/json',
    });
    await user.upload(fileInput, backupFile);

    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });
    expect((onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[1]).toEqual([
      restoredCfg,
      { restore: true },
    ]);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '配置已恢复' })
    );
  });

  it('previews, discards, and persists brand icon selection in AuthSecuritySection', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderSettings();

    const defaultCobaltRadio = screen.getByRole('radio', { name: /翡翠阶梯流/ });
    expect(defaultCobaltRadio).toBeChecked();

    const splitRadio = screen.getByRole('radio', { name: /负空间双折 S/ });
    expect(splitRadio).not.toBeChecked();
    await user.click(splitRadio);
    expect(splitRadio).toBeChecked();

    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: '放弃修改' }));
    expect(splitRadio).not.toBeChecked();
    expect(defaultCobaltRadio).toBeChecked();

    const loopRadio = screen.getByRole('radio', { name: /几何双折环/ });
    await user.click(loopRadio);
    const saveBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(saveBar).getByRole('button', { name: /保存当前设置/ }));

    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const savedArg = (onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][0];
    expect(savedArg.server.brand_icon).toBe('monochrome-loop');
  });

  it('renders semantic nav landmark, updates aria-current on click and custom event, exposes sr-only unsaved status, and passes axe', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/system/update/status': () => ({
        current_version: '0.3.3',
        current_commit: 'abc1234',
        current_channel: 'stable',
        effective_channel: 'stable',
        capability: 'docker_socket',
        can_self_update: true,
        in_docker: true,
        container_image: 'ghcr.io/ringopipe/strmflow:latest',
        target_image: 'ghcr.io/ringopipe/strmflow:latest',
        compose_drift_warning: null,
        pinned_tag_warning: null,
        manual_command: null,
        applying: false,
        last_error: null,
        latest: null,
      }),
    });

    const { container } = renderSettings();

    const nav = screen.getByRole('navigation', { name: '系统设置分组' });
    expect(nav.tagName).toBe('NAV');

    const authBtn = within(nav).getByRole('button', { name: '常规与访问鉴权' });
    const networkBtn = within(nav).getByRole('button', { name: '网络代理与限流' });
    const loggingBtn = within(nav).getByRole('button', { name: '日志文件策略' });

    expect(authBtn).toHaveClass('relative');
    expect(authBtn).toHaveAttribute('aria-current', 'page');
    expect(networkBtn).not.toHaveAttribute('aria-current');
    expect(loggingBtn).not.toHaveAttribute('aria-current');

    // Modify a field in the auth section to trigger the dirty indicator
    const usernameInput = screen.getByLabelText('管理员账号');
    await user.type(usernameInput, '_edited');

    const dirtyAuthBtn = within(nav).getByRole('button', {
      name: '常规与访问鉴权 （有未保存的修改）',
    });
    expect(dirtyAuthBtn).toHaveAttribute('aria-current', 'page');
    const srOnlyMarker = within(dirtyAuthBtn).getByText('（有未保存的修改）');
    expect(srOnlyMarker).toHaveClass('sr-only');
    const decorativeDot = dirtyAuthBtn.querySelector('[aria-hidden="true"]');
    expect(decorativeDot).toBeInTheDocument();

    // Switch section via click
    await user.click(networkBtn);
    expect(networkBtn).toHaveAttribute('aria-current', 'page');
    expect(dirtyAuthBtn).not.toHaveAttribute('aria-current');

    // Switch section via custom window event
    act(() => {
      window.dispatchEvent(
        new CustomEvent('strmflow:open-settings-section', { detail: 'logging' })
      );
    });
    expect(loggingBtn).toHaveAttribute('aria-current', 'page');
    expect(networkBtn).not.toHaveAttribute('aria-current');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('remounts an animate-tab-enter section wrapper on section switch while preserving unsaved draft state', async () => {
    const user = userEvent.setup();
    const { container } = renderSettings();

    const adminInput = screen.getByLabelText('管理员账号');
    await user.clear(adminInput);
    await user.type(adminInput, 'draft_admin');

    const initialWrapper = container.querySelector('.animate-tab-enter');
    expect(initialWrapper).not.toBeNull();

    await user.click(screen.getByRole('button', { name: /网络代理与限流/ }));
    const networkWrapper = container.querySelector('.animate-tab-enter');
    expect(networkWrapper).not.toBeNull();
    expect(networkWrapper).not.toBe(initialWrapper);

    await user.click(screen.getByRole('button', { name: /常规与访问鉴权/ }));
    const returnedWrapper = container.querySelector('.animate-tab-enter');
    expect(returnedWrapper).not.toBeNull();
    expect(returnedWrapper).not.toBe(networkWrapper);
    expect(screen.getByLabelText('管理员账号')).toHaveValue('draft_admin');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();
  });
});
