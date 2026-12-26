import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { EmbyAuditReport } from '../../api/integrations';
import type { EmbyServerConfig } from '../../types/config';
import { makeTask } from '../../test/fixtures';
import { EmbyAuditTab } from './EmbyAuditTab';

const { auditEmbyServerMock, embyForceRefreshMock, fmDeleteMock, notifyMock, confirmDialogMock } =
  vi.hoisted(() => ({
    auditEmbyServerMock: vi.fn(),
    embyForceRefreshMock: vi.fn(),
    fmDeleteMock: vi.fn(),
    notifyMock: vi.fn(),
    confirmDialogMock: vi.fn(),
  }));

vi.mock('../../api/integrations', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../api/integrations')>();
  return {
    ...actual,
    integrationsApi: {
      ...actual.integrationsApi,
      auditEmbyServer: auditEmbyServerMock,
      embyForceRefresh: embyForceRefreshMock,
    },
  };
});

vi.mock('../../api/filemanager', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../api/filemanager')>();
  return {
    ...actual,
    fileManagerApi: {
      ...actual.fileManagerApi,
      fmDelete: fmDeleteMock,
    },
  };
});

vi.mock('../../stores/toastStore', () => ({
  notify: notifyMock,
}));

vi.mock('../ui/confirmContext', () => ({
  useConfirm: () => confirmDialogMock,
}));

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'jf-1',
    name: '主 Jellyfin',
    server_type: 'jellyfin',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: 'secret',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [{ from_prefix: '/data/strm', to_prefix: '/media' }],
    ...overrides,
  };
}

function makeReport(): EmbyAuditReport {
  return {
    server_id: 'jf-1',
    server_name: '主 Jellyfin',
    server_type: 'jellyfin',
    scanned_roots: ['/data/strm/Movies'],
    server_item_count: 2,
    local_strm_count: 3,
    ghost_server_items: [
      {
        item_id: 'item-ghost',
        name: 'Ghost Movie',
        server_path: '/media/Movies/Ghost.strm',
        mapped_local_path: '/data/strm/Movies/Ghost.strm',
      },
    ],
    unindexed_local_strms: [
      {
        local_path: '/data/strm/Movies/Orphan.strm',
        mapped_server_path: '/media/Movies/Orphan.strm',
        target_url: 'http://127.0.0.1:5244/d/orphan.mkv',
      },
    ],
    invalid_strm_files: [
      {
        local_path: '/data/strm/Movies/Empty.strm',
        reason: 'empty',
      },
    ],
    probe_summary: {
      enabled: true,
      sample_limit: 20,
      timeout_ms: 3000,
      sampled_count: 2,
      ok_2xx_3xx: 1,
      broken_4xx_5xx: 1,
      timeout_or_network_error: 0,
      aborted_due_to_429: false,
    },
    dead_302_samples: [
      {
        local_path: '/data/strm/Movies/Dead.strm',
        target_url: 'http://127.0.0.1:5244/d/dead.mkv',
        status: 404,
        category: 'broken4xx5xx',
        error: 'HTTP 404',
      },
    ],
  };
}

describe('EmbyAuditTab', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    auditEmbyServerMock.mockResolvedValue(makeReport());
    embyForceRefreshMock.mockResolvedValue({ results: ['refreshed'] });
    fmDeleteMock.mockResolvedValue({ succeeded: 1, failed: 0, messages: ['已删除'], errors: [] });
    confirmDialogMock.mockResolvedValue(true);
  });

  it('runs library audit, renders drift metrics/tabs, and triggers targeted refresh and confirmed prune', async () => {
    const user = userEvent.setup();
    render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));

    await waitFor(() => {
      expect(auditEmbyServerMock).toHaveBeenCalledWith(
        'jf-1',
        expect.objectContaining({
          check_302: true,
        }),
        expect.anything()
      );
    });

    expect(await screen.findByText('/data/strm/Movies/Orphan.strm')).toBeInTheDocument();

    // Trigger targeted refresh on unindexed item
    await user.click(screen.getByRole('button', { name: '刷新入库' }));
    await waitFor(() => {
      expect(embyForceRefreshMock).toHaveBeenCalledWith(
        expect.objectContaining({
          server_id: 'jf-1',
          target_path: '/data/strm/Movies/Orphan.strm',
        }),
        expect.objectContaining({ signal: expect.any(AbortSignal) })
      );
    });

    // Switch to Ghost Items tab
    await user.click(screen.getByRole('tab', { name: /服务端幽灵条目/ }));
    expect(await screen.findByText('Ghost Movie')).toBeInTheDocument();

    // Switch to Invalid STRM tab and prune with confirmation
    await user.click(screen.getByRole('tab', { name: /无效 STRM 文件/ }));
    expect(await screen.findByText('/data/strm/Movies/Empty.strm')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '清理无效 STRM' }));
    await waitFor(() => {
      expect(confirmDialogMock).toHaveBeenCalledTimes(1);
      expect(fmDeleteMock).toHaveBeenCalledWith({
        medium: 'local',
        item_ids: ['/data/strm/Movies/Empty.strm'],
      });
    });

    // Switch to 302 Probe tab
    await user.click(screen.getByRole('tab', { name: /302 死链抽检/ }));
    expect(await screen.findByText('http://127.0.0.1:5244/d/dead.mkv')).toBeInTheDocument();

    const activeTab = screen.getByRole('tab', { name: /302 死链抽检/ });
    const panelId = activeTab.getAttribute('aria-controls');
    expect(panelId).toBeTruthy();
    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveAttribute('id', panelId);
    expect(panel).toHaveAttribute('aria-labelledby', activeTab.getAttribute('id'));
  });

  it('keeps items in report when fmDelete reports failures', async () => {
    const user = userEvent.setup();
    fmDeleteMock.mockResolvedValue({
      succeeded: 0,
      failed: 1,
      messages: [],
      errors: ['权限不足'],
    });
    render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('/data/strm/Movies/Orphan.strm')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '清理全部孤儿 STRM' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', '权限不足');
    });
    expect(screen.getByText('/data/strm/Movies/Orphan.strm')).toBeInTheDocument();
  });

  it('reports partial_failure on batch refresh and aborts remaining requests on unmount', async () => {
    const user = userEvent.setup();
    const multiDirReport: EmbyAuditReport = {
      ...makeReport(),
      unindexed_local_strms: [
        {
          local_path: '/data/strm/Movies/A/a.strm',
          mapped_server_path: '/media/Movies/A/a.strm',
          target_url: null,
        },
        {
          local_path: '/data/strm/Movies/B/b.strm',
          mapped_server_path: '/media/Movies/B/b.strm',
          target_url: null,
        },
      ],
    };
    auditEmbyServerMock.mockResolvedValue(multiDirReport);
    embyForceRefreshMock
      .mockResolvedValueOnce({ results: ['ok'], partial_failure: false, failed_count: 0 })
      .mockResolvedValueOnce({
        results: ['Emby 刷新失败'],
        partial_failure: true,
        failed_count: 1,
      });

    const { unmount } = render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('/data/strm/Movies/A/a.strm')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '定向刷新未入库目录' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith(
        'error',
        expect.stringContaining('已刷新 1 个目录，1 个失败')
      );
    });
    expect(embyForceRefreshMock).toHaveBeenCalledWith(
      expect.objectContaining({ target_path: '/data/strm/Movies/A' }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );

    // Verify unmount aborts in-flight batch refresh and stops issuing subsequent calls
    embyForceRefreshMock.mockReset();
    let capturedSignal: AbortSignal | undefined;
    embyForceRefreshMock.mockImplementationOnce(
      (_payload: unknown, opts?: { signal?: AbortSignal }) => {
        capturedSignal = opts?.signal;
        return new Promise(() => {});
      }
    );
    await user.click(screen.getByRole('button', { name: '定向刷新未入库目录' }));
    await waitFor(() => {
      expect(embyForceRefreshMock).toHaveBeenCalledTimes(1);
    });
    unmount();
    expect(capturedSignal?.aborted).toBe(true);
    expect(embyForceRefreshMock).toHaveBeenCalledTimes(1);
  });

  it('handles empty server state, server list updates, presetTaskId, and form controls', async () => {
    const user = userEvent.setup();
    const onClearPresetTaskId = vi.fn();
    const taskWithDir = makeTask({
      id: 't1',
      name: '电影同步',
      strm_output_dir: '/data/strm/Movies',
    });
    const taskWithoutDir = makeTask({
      id: 't2',
      name: '默认目录任务',
      strm_output_dir: '',
    });

    const { rerender } = render(
      <EmbyAuditTab
        servers={[]}
        tasks={[taskWithDir, taskWithoutDir]}
        presetTaskId="t1"
        onClearPresetTaskId={onClearPresetTaskId}
      />
    );

    expect(screen.getByText('暂未配置服务器')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '开始媒体库体检' })).toBeDisabled();
    expect(onClearPresetTaskId).toHaveBeenCalledTimes(1);
    expect(screen.getByText('范围根目录：/data/strm/Movies')).toBeInTheDocument();
    expect(screen.getByText('默认目录任务 (默认输出目录)')).toBeInTheDocument();

    const embySrv = makeServer({ id: 'emby-1', name: '主 Emby', server_type: 'emby' });
    const jfSrv = makeServer({ id: 'jf-2', name: '备 Jellyfin', server_type: 'jellyfin' });
    rerender(<EmbyAuditTab servers={[embySrv, jfSrv]} tasks={[taskWithDir, taskWithoutDir]} />);

    const serverSelect = screen.getByLabelText(/目标服务器/);
    expect(serverSelect).toHaveValue('emby-1');
    await user.selectOptions(serverSelect, 'jf-2');
    expect(serverSelect).toHaveValue('jf-2');

    // Removing the selected server falls back to the first remaining server
    rerender(<EmbyAuditTab servers={[embySrv]} tasks={[taskWithDir, taskWithoutDir]} />);
    expect(serverSelect).toHaveValue('emby-1');

    const taskSelect = screen.getByRole('combobox', { name: '按同步任务筛选' });
    await user.selectOptions(taskSelect, 't2');
    expect(screen.queryByText(/范围根目录：/)).not.toBeInTheDocument();

    const libraryInput = screen.getByRole('textbox', { name: '媒体库 ID (可选)' });
    await user.type(libraryInput, ' lib-42 ');

    const sampleInput = screen.getByLabelText('抽检上限');
    fireEvent.change(sampleInput, { target: { value: '120' } });

    const timeoutInput = screen.getByLabelText('超时 (ms)');
    fireEvent.change(timeoutInput, { target: { value: '2500' } });

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    await waitFor(() => {
      expect(auditEmbyServerMock).toHaveBeenCalledWith(
        'emby-1',
        {
          library_id: 'lib-42',
          task_id: 't2',
          check_302: true,
          sample_limit: 120,
          timeout_ms: 2500,
        },
        expect.anything()
      );
    });

    // Toggling check302 hides sample/timeout inputs
    await user.click(screen.getByRole('switch'));
    expect(screen.queryByLabelText('抽检上限')).not.toBeInTheDocument();
  });

  it('auto-selects drift tabs, renders 429 abort banner and empty states, and surfaces audit errors', async () => {
    const user = userEvent.setup();
    const embySrv = makeServer({ id: 'emby-1', name: '主 Emby', server_type: 'emby' });

    // Audit API failure
    auditEmbyServerMock.mockRejectedValueOnce(new Error('audit failed'));
    render(<EmbyAuditTab servers={[embySrv]} tasks={[]} />);
    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', 'audit failed');
    });

    // Ghost-only report auto-selects ghost tab and renders unnamed fallback
    auditEmbyServerMock.mockResolvedValueOnce({
      ...makeReport(),
      server_type: 'emby',
      unindexed_local_strms: [],
      invalid_strm_files: [],
      dead_302_samples: [],
      ghost_server_items: [
        {
          item_id: 'ghost-empty-name',
          name: '',
          server_path: '/media/Ghost.strm',
          mapped_local_path: '/data/strm/Ghost.strm',
        },
      ],
    });
    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('ghost-empty-name')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /服务端幽灵条目/ })).toHaveAttribute(
      'aria-selected',
      'true'
    );

    // Dead 302 report with 429 abort and network-error sample auto-selects dead302 tab
    auditEmbyServerMock.mockResolvedValueOnce({
      ...makeReport(),
      unindexed_local_strms: [],
      ghost_server_items: [],
      invalid_strm_files: [],
      probe_summary: {
        ...makeReport().probe_summary,
        aborted_due_to_429: true,
      },
      dead_302_samples: [
        {
          local_path: '/data/strm/Timeout.strm',
          target_url: 'http://127.0.0.1:5244/d/timeout.mkv',
          status: null,
          category: 'timeout_or_network_error',
          error: null,
        },
      ],
    });
    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('429 熔断')).toBeInTheDocument();
    expect(
      screen.getByText(/检测到连续 2 次 HTTP 429 限流响应，已触发风控保护并立即中止剩余 302 抽检/)
    ).toBeInTheDocument();
    expect(screen.getByText('网络异常')).toBeInTheDocument();

    // Invalid-only report auto-selects invalid tab
    auditEmbyServerMock.mockResolvedValueOnce({
      ...makeReport(),
      unindexed_local_strms: [],
      ghost_server_items: [],
      dead_302_samples: [],
    });
    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    await waitFor(() => {
      expect(screen.getByRole('tab', { name: /无效 STRM 文件/ })).toHaveAttribute(
        'aria-selected',
        'true'
      );
    });

    // Clean report with probe disabled renders all empty states
    auditEmbyServerMock.mockResolvedValueOnce({
      ...makeReport(),
      unindexed_local_strms: [],
      ghost_server_items: [],
      invalid_strm_files: [],
      dead_302_samples: [],
      probe_summary: {
        ...makeReport().probe_summary,
        enabled: false,
        sampled_count: 0,
        ok_2xx_3xx: 0,
        broken_4xx_5xx: 0,
        aborted_due_to_429: false,
      },
    });
    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('未启用')).toBeInTheDocument();
    expect(screen.getByText('一致')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: /未入库本地 STRM/ }));
    expect(screen.getByText('未发现未入库的本地 .strm 文件')).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: /服务端幽灵条目/ }));
    expect(screen.getByText('未发现服务端幽灵条目')).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: /无效 STRM 文件/ }));
    expect(screen.getByText('未发现内容为空或格式无效的 .strm 文件')).toBeInTheDocument();
    await user.click(screen.getByRole('tab', { name: /302 死链抽检/ }));
    expect(screen.getByText('抽检的 302 目标链接全部正常')).toBeInTheDocument();
  });

  it('covers targeted refresh failures, batch refresh success/all-fail/throw, and prune cancel/partial/row actions', async () => {
    const user = userEvent.setup();
    render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('/data/strm/Movies/Orphan.strm')).toBeInTheDocument();

    // Targeted refresh partial failure and thrown error
    embyForceRefreshMock.mockResolvedValueOnce({
      results: ['Emby 不可达'],
      partial_failure: true,
      failed_count: 1,
    });
    await user.click(screen.getByRole('button', { name: '刷新入库' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', 'Emby 不可达');
    });

    embyForceRefreshMock.mockRejectedValueOnce(new Error('network down'));
    await user.click(screen.getByRole('button', { name: '刷新入库' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', 'network down');
    });

    // Batch refresh full success, all-fail, and thrown error
    embyForceRefreshMock.mockResolvedValueOnce({ results: ['ok'], partial_failure: false });
    await user.click(screen.getByRole('button', { name: '定向刷新未入库目录' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('success', '已对 1 个未入库目录触发定向扫库');
    });

    embyForceRefreshMock.mockResolvedValueOnce({
      results: [],
      partial_failure: true,
      failed_count: 1,
    });
    await user.click(screen.getByRole('button', { name: '定向刷新未入库目录' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith(
        'error',
        expect.stringContaining('目录刷新失败：/data/strm/Movies')
      );
    });

    embyForceRefreshMock.mockRejectedValueOnce(new Error('batch failed'));
    await user.click(screen.getByRole('button', { name: '定向刷新未入库目录' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', 'batch failed');
    });

    // Prune cancel does not call fmDelete
    confirmDialogMock.mockResolvedValueOnce(false);
    await user.click(screen.getByRole('button', { name: '清理' }));
    expect(fmDeleteMock).not.toHaveBeenCalled();

    // Prune partial failure surfaces combined count and keeps item
    fmDeleteMock.mockResolvedValueOnce({
      succeeded: 1,
      failed: 1,
      messages: [],
      errors: ['文件被占用'],
    });
    await user.click(screen.getByRole('button', { name: '清理' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith(
        'error',
        '已清理 1 个，失败 1 个（请重新体检同步列表）：文件被占用'
      );
    });

    // Prune rejection surfaces error
    fmDeleteMock.mockRejectedValueOnce(new Error('delete boom'));
    await user.click(screen.getByRole('button', { name: '清理' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('error', 'delete boom');
    });

    // Row-level prune on invalid item succeeds and removes it from list
    await user.click(screen.getByRole('tab', { name: /无效 STRM 文件/ }));
    expect(await screen.findByText('/data/strm/Movies/Empty.strm')).toBeInTheDocument();
    fmDeleteMock.mockResolvedValueOnce({
      succeeded: 1,
      failed: 0,
      messages: [],
      errors: [],
    });
    await user.click(screen.getByRole('button', { name: '清理' }));
    await waitFor(() => {
      expect(notifyMock).toHaveBeenCalledWith('success', '已清理 1 个本地 .strm 文件');
    });
    expect(screen.queryByText('/data/strm/Movies/Empty.strm')).not.toBeInTheDocument();
  });

  it('guards prune against rapid double-clicks and passes axe-core audit', async () => {
    const user = userEvent.setup();
    let resolveConfirm!: (val: boolean) => void;
    confirmDialogMock.mockImplementationOnce(
      () =>
        new Promise<boolean>((resolve) => {
          resolveConfirm = resolve;
        })
    );

    const { container } = render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    expect(await screen.findByText('/data/strm/Movies/Orphan.strm')).toBeInTheDocument();

    const pruneBtn = screen.getByRole('button', { name: '清理' });
    await user.click(pruneBtn);
    await user.click(pruneBtn);
    expect(confirmDialogMock).toHaveBeenCalledTimes(1);

    resolveConfirm(false);
    await waitFor(() => {
      expect(fmDeleteMock).not.toHaveBeenCalled();
    });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('normalizes malformed audit reports safely and announces summary in polite live status region', async () => {
    const user = userEvent.setup();
    auditEmbyServerMock.mockResolvedValueOnce({
      server_id: 'jf-1',
      server_name: '主 Jellyfin',
      server_type: 'jellyfin',
      local_strm_total: Number.NaN,
      server_item_total: -5,
      matched_total: Number.POSITIVE_INFINITY,
      unindexed_local_strms: null,
      ghost_server_items: undefined,
      invalid_strm_files: null,
      probe_302_results: undefined,
      duration_ms: -10,
    } as unknown as EmbyAuditReport);

    render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    const statusRegion = await screen.findByRole('status');
    expect(statusRegion).toHaveAttribute('aria-live', 'polite');
    expect(statusRegion).toHaveTextContent('体检完成：幽灵 0 条，未入库 0 条，302 死链 0 条');
  });

  it('allows multi-digit keyboard entry for timeoutMs and sampleLimit and clamps on blur and submit', async () => {
    const user = userEvent.setup();
    render(
      <EmbyAuditTab
        servers={[makeServer()]}
        tasks={[makeTask({ id: 't1', name: '电影同步', strm_output_dir: '/data/strm/Movies' })]}
      />
    );

    const timeoutInput = screen.getByLabelText('超时 (ms)');
    const sampleInput = screen.getByLabelText('抽检上限');

    await user.clear(timeoutInput);
    await user.type(timeoutInput, '500');
    expect(timeoutInput).toHaveValue(500);

    await user.clear(timeoutInput);
    await user.type(timeoutInput, '2000');
    expect(timeoutInput).toHaveValue(2000);

    await user.clear(sampleInput);
    await user.type(sampleInput, '25');
    expect(sampleInput).toHaveValue(25);

    await user.click(screen.getByRole('button', { name: '开始媒体库体检' }));
    await waitFor(() => {
      expect(auditEmbyServerMock).toHaveBeenCalledWith(
        'jf-1',
        expect.objectContaining({
          sample_limit: 25,
          timeout_ms: 2000,
        }),
        expect.anything()
      );
    });

    await user.clear(timeoutInput);
    await user.type(timeoutInput, '50');
    expect(timeoutInput).toHaveValue(50);
    await user.tab();
    expect(timeoutInput).toHaveValue(100);

    await user.clear(timeoutInput);
    await user.type(timeoutInput, '9999');
    await user.tab();
    expect(timeoutInput).toHaveValue(5000);

    await user.clear(timeoutInput);
    await user.tab();
    expect(timeoutInput).toHaveValue(5000);

    await user.clear(sampleInput);
    await user.type(sampleInput, '999');
    await user.tab();
    expect(sampleInput).toHaveValue(200);

    await user.clear(sampleInput);
    await user.type(sampleInput, '0');
    await user.tab();
    expect(sampleInput).toHaveValue(1);
  });
});
