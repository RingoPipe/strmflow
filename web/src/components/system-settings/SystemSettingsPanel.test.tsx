import { act, cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { resetAppDomainsStore, setAppConfig } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { TooltipProvider } from '../ui/Tooltip';
import {
  buildConfigBackupFilename,
  buildGdWebhookCallbackUrl,
  computeSectionDirty,
  DEFAULT_STRM_DEFS,
  formatOutboundAllowlist,
  normalizeSystemConfig,
  parseOutboundAllowlist,
  SETTINGS_SECTIONS,
  SystemSettingsPanel,
} from './index';

describe('SystemSettingsPanel', () => {
  afterEach(() => {
    cleanup();
    resetAppDomainsStore();
    localStorage.clear();
    vi.restoreAllMocks();
  });

  it('re-exports public helpers, constants, and component from barrel index', () => {
    expect(SystemSettingsPanel).toBeTypeOf('function');
    expect(SETTINGS_SECTIONS.length).toBe(7);
    expect(DEFAULT_STRM_DEFS.default_strm_mode).toBe('cloud');
    expect(buildConfigBackupFilename).toBeTypeOf('function');
    expect(buildGdWebhookCallbackUrl).toBeTypeOf('function');
    expect(computeSectionDirty).toBeTypeOf('function');
    expect(formatOutboundAllowlist).toBeTypeOf('function');
    expect(normalizeSystemConfig).toBeTypeOf('function');
    expect(parseOutboundAllowlist).toBeTypeOf('function');
  });

  it('returns null when app config is not yet loaded', () => {
    resetAppDomainsStore();
    const { container } = render(
      <TooltipProvider>
        <ConfirmProvider>
          <SystemSettingsPanel />
        </ConfirmProvider>
      </TooltipProvider>
    );
    expect(container).toBeEmptyDOMElement();
  });

  it('renders panel, tracks dirty changes, saves settings, hides save button on backup tab, and passes axe', async () => {
    const user = userEvent.setup();
    const initialConfig = makeConfig();
    setAppConfig(initialConfig);
    const saveSpy = vi.spyOn(appDomainsStore, 'saveAppConfig').mockResolvedValue(initialConfig);

    const { container } = render(
      <TooltipProvider>
        <ConfirmProvider>
          <SystemSettingsPanel />
        </ConfirmProvider>
      </TooltipProvider>
    );

    expect(screen.getByRole('heading', { name: '系统设置' })).toBeInTheDocument();

    const saveBtn = screen.getByRole('button', { name: /保存当前设置/ });
    expect(saveBtn).toBeDisabled();

    // Edit username to mark auth section dirty
    const usernameInput = screen.getByLabelText('管理员账号');
    await user.clear(usernameInput);
    await user.type(usernameInput, 'new_admin');

    expect(saveBtn).toBeEnabled();
    expect(screen.getByRole('button', { name: /常规与访问鉴权/ })).toHaveTextContent(
      '（有未保存的修改）'
    );

    // Save changes via header button
    await user.click(saveBtn);
    await waitFor(() => {
      expect(saveSpy).toHaveBeenCalledTimes(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '系统设置已保存' })
    );

    // Switch to backup tab -> header save button is hidden
    await user.click(screen.getByRole('button', { name: '配置备份与恢复' }));
    expect(screen.queryByRole('button', { name: /保存当前设置/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /导出 JSON 配置文件/ })).toBeInTheDocument();

    // CustomEvent switches back to network section
    act(() => {
      window.dispatchEvent(
        new CustomEvent('strmflow:open-settings-section', { detail: 'network' })
      );
    });
    expect(screen.getByLabelText('代理服务器')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /保存当前设置/ })).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
