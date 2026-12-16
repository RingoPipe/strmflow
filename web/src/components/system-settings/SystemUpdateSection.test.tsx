import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { installFetchRouter, makeConfig } from '../../test/fixtures';
import { SystemUpdateSection } from './SystemUpdateSection';

describe('SystemUpdateSection', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('loads update status, checks for updates, and requires confirmation on cross-channel drift', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'GET /api/system/update/status': () => ({
        current_version: '0.2.1',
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
        manual_command: 'docker compose pull && docker compose up -d',
        applying: false,
        last_error: null,
        latest: null,
      }),
      'POST /api/system/update/check': () => ({
        current_version: '0.2.1',
        current_commit: 'abc1234',
        current_channel: 'stable',
        effective_channel: 'dev',
        capability: 'docker_socket',
        can_self_update: true,
        in_docker: true,
        container_image: 'ghcr.io/ringopipe/strmflow:latest',
        target_image: 'ghcr.io/ringopipe/strmflow:dev',
        compose_drift_warning: '当前容器以 :latest 启动，跨通道更新后请同步修改 compose.yaml',
        pinned_tag_warning: null,
        manual_command: null,
        applying: false,
        last_error: null,
        latest: {
          channel: 'dev',
          latest_version: 'dev-9999999',
          latest_commit: '9999999',
          has_update: true,
          published_at: '2026-12-14T06:00:00Z',
          release_url: 'https://github.com/RingoPipe/strmflow/commit/9999999',
          release_notes: 'feat: self update',
          checked_at: '2026-12-14T06:01:00Z',
        },
      }),
      'POST /api/system/update/apply': () => ({
        started: true,
        will_restart: false,
        capability: 'docker_socket',
        target_version: 'dev-9999999',
        message: '已触发更新',
      }),
    });

    const onChange = vi.fn();
    const notify = vi.fn();
    render(<SystemUpdateSection draft={makeConfig()} onChange={onChange} notify={notify} />);

    await waitFor(() => {
      expect(screen.getByText(/当前版本 v0\.2\.1/)).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /立即检查更新/ }));

    await waitFor(() => {
      expect(screen.getByText(/发现新版本：dev-9999999/)).toBeInTheDocument();
    });

    // First click on cross-channel update should display inline drift confirmation instead of firing API.
    await user.click(screen.getByRole('button', { name: /立即更新/ }));
    expect(screen.getByRole('button', { name: /我已知晓，确认跨通道更新/ })).toBeInTheDocument();
    expect(calls.some((c) => c.url === '/api/system/update/apply')).toBe(false);

    await user.click(screen.getByRole('button', { name: /我已知晓，确认跨通道更新/ }));
    await waitFor(() => {
      const applyCall = calls.find((c) => c.url === '/api/system/update/apply');
      expect(applyCall?.body).toMatchObject({ allow_channel_switch: true });
    });
    expect(notify).toHaveBeenCalledWith('success', '已触发更新');
  });

  it('notifies with info level when remote image matches current container while CI is building', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'GET /api/system/update/status': () => ({
        current_version: '0.3.3',
        current_commit: '958231e',
        current_channel: 'dev',
        effective_channel: 'dev',
        capability: 'docker_socket',
        can_self_update: true,
        in_docker: true,
        container_image: 'ghcr.io/ringopipe/strmflow:dev',
        target_image: 'ghcr.io/ringopipe/strmflow:dev',
        compose_drift_warning: null,
        pinned_tag_warning: null,
        manual_command: null,
        applying: false,
        last_error: null,
        latest: {
          channel: 'dev',
          latest_version: 'dev-afd9fc1',
          latest_commit: 'afd9fc1',
          has_update: true,
          published_at: '2026-12-16T05:59:28Z',
          release_url: 'https://github.com/RingoPipe/strmflow/commit/afd9fc1',
          release_notes: 'fix(web): unify tabbed modal heights',
          checked_at: '2026-12-16T06:01:00Z',
        },
      }),
      'POST /api/system/update/apply': () => ({
        started: false,
        will_restart: false,
        capability: 'docker_socket',
        target_version: 'dev-afd9fc1',
        message:
          '已检测到新版本 dev-afd9fc1，但远端镜像 (ghcr.io/ringopipe/strmflow:dev) 与当前容器一致；CI 镜像可能仍在构建发布中，请 3–5 分钟后重试',
      }),
    });

    const notify = vi.fn();
    render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} notify={notify} />);

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /立即更新/ })).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /立即更新/ }));
    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith(
        'info',
        expect.stringContaining('CI 镜像可能仍在构建发布中')
      );
    });
  });
});
