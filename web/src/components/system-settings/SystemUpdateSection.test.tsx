import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../api/auth';
import { installFetchRouter, makeConfig } from '../../test/fixtures';
import type { UpdateStatusSnapshot } from '../../types/config';
import * as clipboardUtils from '../../utils/clipboard';
import { getToasts } from '../../stores/toastStore';
import { SystemUpdateSection } from './SystemUpdateSection';

function makeSnapshot(overrides: Partial<UpdateStatusSnapshot> = {}): UpdateStatusSnapshot {
  return {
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
    ...overrides,
  };
}

describe('SystemUpdateSection', () => {
  afterEach(() => {
    vi.useRealTimers();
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
    render(<SystemUpdateSection draft={makeConfig()} onChange={onChange} />);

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已触发更新' })
    );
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

    render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /立即更新/ })).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: /立即更新/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'info',
          text: expect.stringContaining('CI 镜像可能仍在构建发布中'),
        })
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

    const { container } = render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);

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

  it('aborts prior status request and ignores stale responses on out-of-order channel switches', async () => {
    let resolveStable!: (snap: UpdateStatusSnapshot) => void;
    let resolveDev!: (snap: UpdateStatusSnapshot) => void;
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(authApi, 'getUpdateStatus').mockImplementation((opts) => {
      signals.push(opts?.signal);
      if (opts?.channel === 'dev') {
        return new Promise<UpdateStatusSnapshot>((resolve) => {
          resolveDev = resolve;
        });
      }
      return new Promise<UpdateStatusSnapshot>((resolve) => {
        resolveStable = resolve;
      });
    });

    const initialDraft = makeConfig();
    const { rerender } = render(
      <SystemUpdateSection
        draft={{ ...initialDraft, update: { ...initialDraft.update!, channel: 'stable' } }}
        onChange={vi.fn()}
      />
    );

    expect(signals).toHaveLength(1);
    expect(signals[0]?.aborted).toBe(false);

    rerender(
      <SystemUpdateSection
        draft={{ ...initialDraft, update: { ...initialDraft.update!, channel: 'dev' } }}
        onChange={vi.fn()}
      />
    );

    expect(signals).toHaveLength(2);
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    await act(async () => {
      resolveDev(
        makeSnapshot({
          current_version: '0.4.0-dev',
          current_channel: 'dev',
          effective_channel: 'dev',
        })
      );
      await Promise.resolve();
    });

    expect(screen.getByText(/当前版本 v0\.4\.0-dev/)).toBeInTheDocument();

    // Late resolution from the canceled stable request must not overwrite dev status
    await act(async () => {
      resolveStable(
        makeSnapshot({
          current_version: '0.1.0-stale',
          current_channel: 'stable',
          effective_channel: 'stable',
        })
      );
      await Promise.resolve();
    });

    expect(screen.getByText(/当前版本 v0\.4\.0-dev/)).toBeInTheDocument();
    expect(screen.queryByText(/0\.1\.0-stale/)).not.toBeInTheDocument();
    expect(getToasts().filter((t) => t.type === 'error')).toHaveLength(0);
  });

  it('polls /healthz single-flight without overlap, survives channel switches, and cleans up on unmount', async () => {
    vi.useFakeTimers();

    vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
      makeSnapshot({
        can_self_update: true,
        latest: {
          channel: 'stable',
          latest_version: 'v0.3.4',
          latest_commit: '1234567',
          has_update: true,
          published_at: '2026-12-16T06:00:00Z',
          release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.4',
          release_notes: '',
          checked_at: '2026-12-16T06:01:00Z',
        },
      })
    );
    vi.spyOn(authApi, 'applyUpdate').mockResolvedValue({
      started: true,
      will_restart: true,
      capability: 'docker_socket',
      target_version: 'v0.3.4',
      message: '已触发重启更新',
    });

    const healthzResolvers: Array<(resp: Response) => void> = [];
    const healthzSignals: Array<AbortSignal | undefined> = [];
    const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation((input, init) => {
      if (String(input) === '/healthz') {
        healthzSignals.push(init?.signal ?? undefined);
        return new Promise<Response>((resolve) => {
          healthzResolvers.push(resolve);
        });
      }
      return Promise.reject(new Error(`Unexpected fetch: ${String(input)}`));
    });

    const initialDraft = makeConfig();
    const { rerender, unmount } = render(
      <SystemUpdateSection
        draft={{ ...initialDraft, update: { ...initialDraft.update!, channel: 'stable' } }}
        onChange={vi.fn()}
      />
    );

    await act(async () => {
      await Promise.resolve();
    });

    const applyBtn = screen.getByRole('button', { name: /立即更新/ });
    await act(async () => {
      fireEvent.click(applyBtn);
      await Promise.resolve();
    });

    expect(
      screen.getByText('更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...')
    ).toBeInTheDocument();

    // Advance 2000ms to fire the first /healthz probe
    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    // Advancing another 6000ms while the first /healthz is still pending must not overlap
    await act(async () => {
      vi.advanceTimersByTime(6000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    // Switching channel must not abort or cancel the active restart poll
    rerender(
      <SystemUpdateSection
        draft={{ ...initialDraft, update: { ...initialDraft.update!, channel: 'dev' } }}
        onChange={vi.fn()}
      />
    );
    expect(healthzSignals[0]?.aborted).toBe(false);

    // Settle the first probe with 503 (still restarting), then advance 2000ms for probe 2
    await act(async () => {
      healthzResolvers[0](new Response('', { status: 503 }));
      await Promise.resolve();
    });
    await act(async () => {
      vi.advanceTimersByTime(2000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(2);

    // Unmounting aborts the in-flight probe and prevents further polling
    unmount();
    expect(healthzSignals[1]?.aborted).toBe(true);
    await act(async () => {
      vi.advanceTimersByTime(10000);
    });
    expect(fetchSpy).toHaveBeenCalledTimes(2);
  });

  it('delegates manual command copying to copyToClipboard and notifies success or error', async () => {
    const user = userEvent.setup();
    vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
      makeSnapshot({
        capability: 'docker_manual',
        can_self_update: false,
        manual_command: 'docker compose pull && docker compose up -d',
      })
    );
    const copySpy = vi
      .spyOn(clipboardUtils, 'copyToClipboard')
      .mockResolvedValueOnce(true)
      .mockResolvedValueOnce(false);

    render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);

    const copyBtn = await screen.findByRole('button', { name: /复制命令/ });
    await user.click(copyBtn);
    expect(copySpy).toHaveBeenCalledWith('docker compose pull && docker compose up -d');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '更新命令已复制到剪贴板' })
    );

    await user.click(copyBtn);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '复制失败，请手动选中复制' })
    );
  });

  it('waits for a new boot_id instead of reloading at 12s, disables channel select while restarting, and reloads once boot_id changes', async () => {
    vi.useFakeTimers();

    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
        makeSnapshot({
          boot_id: 'boot-old-1',
          can_self_update: true,
          latest: {
            channel: 'stable',
            latest_version: 'v0.3.4',
            latest_commit: '1234567',
            has_update: true,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.4',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })
      );
      vi.spyOn(authApi, 'applyUpdate').mockResolvedValue({
        started: true,
        will_restart: true,
        capability: 'native_binary',
        target_version: 'v0.3.4',
        message: '已触发重启更新',
      });

      let pollCount = 0;
      vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        if (String(input) === '/healthz') {
          pollCount += 1;
          const bootId = pollCount <= 8 ? 'boot-old-1' : 'boot-new-2';
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok', boot_id: bootId, version: '0.3.4' }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            })
          );
        }
        return Promise.reject(new Error(`Unexpected fetch: ${String(input)}`));
      });

      render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);
      await act(async () => {
        await Promise.resolve();
      });

      const channelSelect = screen.getByLabelText('更新通道') as HTMLSelectElement;
      expect(channelSelect).not.toBeDisabled();

      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: /立即更新/ }));
        await Promise.resolve();
      });

      // Channel selector must be disabled while restarting
      expect(channelSelect).toBeDisabled();

      // 8 polls (16s > old 12s blind reload) with the same boot_id must NOT trigger reload
      for (let i = 0; i < 8; i += 1) {
        await act(async () => {
          vi.advanceTimersByTime(2000);
          await Promise.resolve();
          await Promise.resolve();
        });
      }
      expect(pollCount).toBe(8);
      expect(reloadSpy).not.toHaveBeenCalled();

      // Poll 9 returns the new boot_id -> reloads promptly
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(pollCount).toBe(9);
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('reloads via /readyz fallback after offline transition when boot_id is absent', async () => {
    vi.useFakeTimers();

    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
        makeSnapshot({
          can_self_update: true,
          latest: {
            channel: 'stable',
            latest_version: 'v0.3.4',
            latest_commit: '1234567',
            has_update: true,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.4',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })
      );
      vi.spyOn(authApi, 'applyUpdate').mockResolvedValue({
        started: true,
        will_restart: true,
        capability: 'native_binary',
        target_version: 'v0.3.4',
        message: '已触发重启更新',
      });

      let healthzCalls = 0;
      const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        const url = String(input);
        if (url === '/healthz') {
          healthzCalls += 1;
          if (healthzCalls === 1) {
            return Promise.reject(new TypeError('Failed to fetch'));
          }
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ok' }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            })
          );
        }
        if (url === '/readyz') {
          return Promise.resolve(
            new Response(JSON.stringify({ status: 'ready' }), {
              status: 200,
              headers: { 'Content-Type': 'application/json' },
            })
          );
        }
        return Promise.reject(new Error(`Unexpected fetch: ${url}`));
      });

      render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);
      await act(async () => {
        await Promise.resolve();
      });

      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: /立即更新/ }));
        await Promise.resolve();
      });

      // Poll 1: network error marks sawOffline = true
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
      });
      expect(reloadSpy).not.toHaveBeenCalled();

      // Poll 2: /healthz 200 without boot_id falls back to /readyz 200 -> reload
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(fetchSpy).toHaveBeenCalledWith(
        '/readyz',
        expect.objectContaining({ cache: 'no-store' })
      );
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('stops polling, resets restarting state, and notifies after 45 restart poll attempts time out', async () => {
    vi.useFakeTimers();

    const reloadSpy = vi.fn();
    const originalLocation = window.location;
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    try {
      vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(
        makeSnapshot({
          boot_id: 'boot-old-1',
          can_self_update: true,
          latest: {
            channel: 'stable',
            latest_version: 'v0.3.4',
            latest_commit: '1234567',
            has_update: true,
            published_at: '2026-12-16T06:00:00Z',
            release_url: 'https://github.com/RingoPipe/strmflow/releases/v0.3.4',
            release_notes: '',
            checked_at: '2026-12-16T06:01:00Z',
          },
        })
      );
      vi.spyOn(authApi, 'applyUpdate').mockResolvedValue({
        started: true,
        will_restart: true,
        capability: 'native_binary',
        target_version: 'v0.3.4',
        message: '已触发重启更新',
      });

      const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation((input) => {
        if (String(input) === '/healthz') {
          return Promise.resolve(
            new Response(
              JSON.stringify({ status: 'ok', boot_id: 'boot-old-1', version: '0.3.3' }),
              {
                status: 200,
                headers: { 'Content-Type': 'application/json' },
              }
            )
          );
        }
        return Promise.reject(new Error(`Unexpected fetch: ${String(input)}`));
      });

      render(<SystemUpdateSection draft={makeConfig()} onChange={vi.fn()} />);
      await act(async () => {
        await Promise.resolve();
      });

      const channelSelect = screen.getByLabelText('更新通道') as HTMLSelectElement;
      await act(async () => {
        fireEvent.click(screen.getByRole('button', { name: /立即更新/ }));
        await Promise.resolve();
      });

      expect(channelSelect).toBeDisabled();
      expect(
        screen.getByText('更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...')
      ).toBeInTheDocument();

      for (let i = 0; i < 45; i += 1) {
        await act(async () => {
          vi.advanceTimersByTime(2000);
          await Promise.resolve();
          await Promise.resolve();
        });
      }

      expect(fetchSpy).toHaveBeenCalledTimes(45);
      expect(reloadSpy).not.toHaveBeenCalled();
      expect(channelSelect).not.toBeDisabled();
      expect(
        screen.queryByText('更新已下发，服务正在重启切换中，恢复健康后页面将自动刷新...')
      ).not.toBeInTheDocument();
      expect(getToasts()).toContainEqual(
        expect.objectContaining({
          type: 'info',
          text: '等待重启超时，请手动刷新页面确认新版本状态',
        })
      );

      // Advancing further must not schedule additional /healthz polls after timeout
      await act(async () => {
        vi.advanceTimersByTime(10000);
        await Promise.resolve();
      });
      expect(fetchSpy).toHaveBeenCalledTimes(45);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
    }
  });

  it('patches draft.update via onChange even when draft.update starts undefined', async () => {
    const user = userEvent.setup();
    vi.spyOn(authApi, 'getUpdateStatus').mockResolvedValue(makeSnapshot());
    const onChange = vi.fn();
    const draft = makeConfig({ update: undefined });

    render(<SystemUpdateSection draft={draft} onChange={onChange} />);

    await waitFor(() => {
      expect(screen.getByText(/当前版本 v0\.3\.3/)).toBeInTheDocument();
    });

    await user.selectOptions(screen.getByLabelText('更新通道'), 'dev');
    expect(onChange).toHaveBeenCalledWith(
      expect.objectContaining({
        update: expect.objectContaining({ channel: 'dev' }),
      })
    );
  });
});
