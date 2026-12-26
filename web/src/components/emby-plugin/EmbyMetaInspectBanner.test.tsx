import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { EmbyForceRefreshInspectResp } from '../../api/integrations';
import { EmbyMetaInspectBanner } from './EmbyMetaInspectBanner';

function makeInspect(
  overrides: Partial<EmbyForceRefreshInspectResp> = {}
): EmbyForceRefreshInspectResp {
  return {
    resolved_path: '/data/strm/Anime',
    matched_task: {
      task_id: 't1',
      task_name: 'AnimeTask',
      drive_id: 'drv-1',
      drive_name: 'gdshare',
      cloud_dir_path: '/gdshare/Anime',
      local_dir_path: '/data/strm/Anime',
      conflict_policy: 'NewerWins',
      download_missing_meta: true,
    },
    cloud_meta_count: 5,
    missing_local_count: 3,
    diff_local_count: 2,
    synced_identical_count: 1,
    oversized_count: 1,
    sample_missing_names: ['a.jpg', 'b.jpg'],
    sample_diff_names: ['poster.jpg'],
    can_pull_cloud_meta: true,
    ...overrides,
  };
}

describe('EmbyMetaInspectBanner', () => {
  it('renders loading status, error alert, and null empty states', () => {
    const { container, rerender } = render(
      <EmbyMetaInspectBanner inspect={null} loading={true} error="" />
    );
    expect(screen.getByRole('status')).toHaveTextContent('正在探测网盘与本地元数据状态...');

    rerender(<EmbyMetaInspectBanner inspect={null} loading={false} error="网络超时" />);
    expect(screen.getByRole('alert')).toHaveTextContent('元数据状态探测失败：网络超时');

    rerender(<EmbyMetaInspectBanner inspect={null} loading={false} error="" />);
    expect(container).toBeEmptyDOMElement();
  });

  it('renders matched task counts, truncation suffixes, reason, and hides samples in compact mode', () => {
    const inspect = makeInspect({ reason: '部分文件超过大小阈值' });
    const { rerender } = render(
      <EmbyMetaInspectBanner inspect={inspect} loading={false} error="" />
    );

    expect(screen.getByRole('status')).toHaveTextContent('关联任务「AnimeTask」 · gdshare');
    expect(screen.getByText('关联任务「AnimeTask」 · gdshare')).toBeInTheDocument();
    expect(screen.getByText('超限跳过')).toBeInTheDocument();
    expect(screen.getByText('部分文件超过大小阈值')).toBeInTheDocument();
    expect(screen.getByText('缺失样例：a.jpg、b.jpg 等')).toBeInTheDocument();
    expect(screen.getByText('差异样例：poster.jpg 等')).toBeInTheDocument();

    // Compact mode hides sample lines
    rerender(<EmbyMetaInspectBanner inspect={inspect} loading={false} error="" compact />);
    expect(screen.queryByText(/缺失样例/)).not.toBeInTheDocument();
    expect(screen.queryByText(/差异样例/)).not.toBeInTheDocument();
  });

  it('handles unmatched tasks without reason, tasks without drive_name, and non-array sample fallbacks', () => {
    const { rerender } = render(
      <EmbyMetaInspectBanner
        inspect={makeInspect({ matched_task: null, reason: undefined })}
        loading={false}
        error=""
      />
    );
    expect(
      screen.getByText('未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）')
    ).toBeInTheDocument();

    const taskWithoutDrive = makeInspect({
      matched_task: {
        task_id: 't2',
        task_name: 'LocalOnly',
        drive_id: '',
        drive_name: '',
        cloud_dir_path: '',
        local_dir_path: '/data/strm/LocalOnly',
        conflict_policy: 'KeepLocal',
        download_missing_meta: false,
      },
      missing_local_count: 0,
      diff_local_count: 0,
      oversized_count: 0,
      sample_missing_names: undefined as unknown as string[],
      sample_diff_names: undefined as unknown as string[],
    });

    rerender(<EmbyMetaInspectBanner inspect={taskWithoutDrive} loading={false} error="" />);
    expect(screen.getByText('关联任务「LocalOnly」')).toBeInTheDocument();
    expect(screen.queryByText('超限跳过')).not.toBeInTheDocument();
  });
});
