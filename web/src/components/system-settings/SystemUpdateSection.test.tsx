import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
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

  it('announces restarting, compose drift, and pinned-tag banners via polite status regions, exposes Watchtower DisclosureButton state, and passes axe', async () => {
    const user = userEvent.setup();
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
      'POST /api/system/update/check': () => ({
        current_version: '0.3.3',
        current_commit: '958231e',
        current_channel: 'stable',
        effective_channel: 'dev',
        capability: 'docker_socket',
        can_self_update: true,
        in_docker: true,
        container_image: 'ghcr.io/ringopipe/strmflow:v0.3.3',
        target_image: 'ghcr.io/ringopipe/strmflow:dev',
        compose_drift_warning: '当前容器与目标通道不一致，请更新 compose.yaml',
        pinned_tag_warning: '当前容器使用固定版本标签 v0.3.3',
        manual_command: null,
        applying: false,
        last_error: null,
        latest: {
          channel: 'dev',
          latest_version: 'dev-1234567',
          latest_commit: '1234567',
          has_update: true,
          published_at: '2026-12-16T05:59:28Z',
          release_url: 'https://github.com/RingoPipe/strmflow/commit/1234567',
          release_notes: 'fix: update live regions',
          checked_at: '2026-12-16T06:01:00Z',
        },
      }),
      'POST /api/system/update/apply': () => ({
        started: true,
        will_restart: true,
        capability: 'docker_socket',
        target_version: 'dev-1234567',
        message: '已触发重启更新',
      }),
    });

    const { container } = render(
      <SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} notify={vi.fn()} />
    );

    // Polite live-region containers are mounted before dynamic banners appear
    const initialStatusRegions = screen.getAllByRole('status');
    expect(initialStatusRegions).toHaveLength(3);
    for (const region of initialStatusRegions) {
      expect(region).toHaveAttribute('aria-live', 'polite');
    }

    await waitFor(() => {
      expect(screen.getByText(/当前版本 v0\.3\.3/)).toBeInTheDocument();
    });

    // Watchtower DisclosureButton starts collapsed without dangling aria-controls
    const watchtowerToggle = screen.getByRole('button', {
      name: /展开可选 Watchtower HTTP API 配置/,
    });
    expect(watchtowerToggle).toHaveAttribute('aria-expanded', 'false');
    expect(watchtowerToggle).not.toHaveAttribute('aria-controls');

    await user.click(watchtowerToggle);
    expect(watchtowerToggle).toHaveAttribute('aria-expanded', 'true');
    const controlsId = watchtowerToggle.getAttribute('aria-controls');
    expect(controlsId).toBeTruthy();
    const watchtowerPanel = document.getElementById(controlsId!);
    expect(watchtowerPanel).toBeInTheDocument();
    expect(within(watchtowerPanel!).getByLabelText('Watchtower URL')).toBeInTheDocument();
    expect(within(watchtowerPanel!).getByLabelText('Watchtower Token')).toBeInTheDocument();

    // Check for updates to trigger compose drift and pinned-tag warnings
    await user.click(screen.getByRole('button', { name: /立即检查更新/ }));
    await waitFor(() => {
      expect(screen.getByText('当前容器与目标通道不一致，请更新 compose.yaml')).toBeInTheDocument();
    });

    const driftMessage = screen.getByText('当前容器与目标通道不一致，请更新 compose.yaml');
    const driftLiveRegion = driftMessage.closest('[role="status"]');
    expect(driftLiveRegion).toHaveAttribute('aria-live', 'polite');
    expect(driftLiveRegion?.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const pinnedMessage = screen.getByText('当前容器使用固定版本标签 v0.3.3');
    const pinnedLiveRegion = pinnedMessage.closest('[role="status"]');
    expect(pinnedLiveRegion).toHaveAttribute('aria-live', 'polite');

    // Opening drift confirmation keeps action buttons outside the live text element
    await user.click(screen.getByRole('button', { name: /立即更新/ }));
    const confirmBtn = screen.getByRole('button', { name: '我已知晓，确认跨通道更新' });
    const cancelBtn = screen.getByRole('button', { name: '取消' });
    expect(driftLiveRegion?.contains(confirmBtn)).toBe(false);
    expect(driftLiveRegion?.contains(cancelBtn)).toBe(false);

    // Confirm update to trigger restarting banner inside its polite status region
    await user.click(confirmBtn);
    await waitFor(() => {
      expect(
        screen.getByText('更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...')
      ).toBeInTheDocument();
    });
    const restartBanner = screen.getByText(
      '更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...'
    );
    expect(restartBanner.closest('[role="status"]')).toHaveAttribute('aria-live', 'polite');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
