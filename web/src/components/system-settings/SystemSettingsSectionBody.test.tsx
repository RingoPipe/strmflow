import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { TooltipProvider } from '../ui/Tooltip';
import { DEFAULT_STRM_DEFS, type SettingsSection } from './systemSettingsTypes';
import { SystemSettingsSectionBody } from './SystemSettingsSectionBody';

describe('SystemSettingsSectionBody', () => {
  it.each<[SettingsSection, RegExp]>([
    ['auth', /管理员账号/],
    ['network', /代理服务器/],
    ['webhook', /公网 HTTPS 域名/],
    ['defaults', /默认输出根目录/],
    ['logging', /日志级别/],
    ['update', /更新通道/],
    ['backup', /导出 JSON 配置文件/],
  ])('renders the %s section body', (section, expectedPattern) => {
    installFetchRouter({
      'GET /api/system/update/status': () => ({
        current_version: '0.3.3',
        current_commit: '958231e',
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

    render(
      <TooltipProvider>
        <ConfirmProvider>
          <SystemSettingsSectionBody
            section={section}
            draft={makeConfig()}
            defs={{ ...DEFAULT_STRM_DEFS }}
            allowlistText="127.0.0.1"
            onChange={vi.fn()}
            onPatchDefs={vi.fn()}
            onAllowlistTextChange={vi.fn()}
            onRestoreConfig={vi.fn(async () => {})}
          />
        </ConfirmProvider>
      </TooltipProvider>
    );

    expect(screen.getByText(expectedPattern)).toBeInTheDocument();
  });
});
