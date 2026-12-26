import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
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
        })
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
});
