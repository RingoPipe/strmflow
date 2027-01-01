import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { RuleEvalReport } from '../../../types/mediaCatalog';
import { RulePreviewModal } from './RulePreviewModal';

const BASE_REPORT: RuleEvalReport = {
  rule_id: 'rule-1',
  rule_name: '完结新番归档',
  dry_run: true,
  matched_count: 0,
  executed_count: 0,
  approval_batch_id: null,
  candidates: [],
  errors: [],
};

describe('RulePreviewModal', () => {
  it('does not render modal content when report is null', () => {
    render(<RulePreviewModal report={null} onClose={vi.fn()} />);
    expect(screen.queryByText(/模拟演练结果/)).not.toBeInTheDocument();
  });

  it('renders empty state when report has zero matching candidates', () => {
    const onClose = vi.fn();
    render(<RulePreviewModal report={BASE_REPORT} onClose={onClose} />);

    expect(screen.getByText('模拟演练结果：完结新番归档')).toBeInTheDocument();
    expect(screen.getByText('当前暂无满足完结与多版本齐集条件的条目')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders matched candidate rows with titles and summaries', () => {
    render(
      <RulePreviewModal
        report={{
          ...BASE_REPORT,
          matched_count: 2,
          candidates: [
            {
              item_key: 'season:f1:1',
              folder_id: 'f1',
              title: '葬送的芙莉莲 · Season 1',
              granularity: 'season',
              season_number: 1,
              season_folder_id: 'sf1',
              season_folder_name: 'Season 1',
              summary: 'Season 1 完结',
            },
            {
              item_key: 'series:f2',
              folder_id: 'f2',
              title: '孤独摇滚',
              granularity: 'series',
              season_number: null,
              season_folder_id: '',
              season_folder_name: '',
              summary: '全剧完结',
            },
          ],
        }}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText('葬送的芙莉莲 · Season 1')).toBeInTheDocument();
    expect(screen.getByText('Season 1 完结')).toBeInTheDocument();
    expect(screen.getByText('孤独摇滚')).toBeInTheDocument();
    expect(screen.getByText('全剧完结')).toBeInTheDocument();
  });

  it('renders dry-run error warnings in an accessible alert region', () => {
    render(
      <RulePreviewModal
        report={{
          ...BASE_REPORT,
          errors: ['源目录读取超时', 'TMDB 限流'],
        }}
        onClose={vi.fn()}
      />
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('演练警告（2）');
    expect(alert).toHaveTextContent('源目录读取超时');
    expect(alert).toHaveTextContent('TMDB 限流');
  });

  it('renders approval badge and long connector-cluster summary without collapsing title', () => {
    render(
      <RulePreviewModal
        report={{
          ...BASE_REPORT,
          matched_count: 1,
          candidates: [
            {
              item_key: 'series:ranma',
              folder_id: 'ranma',
              title: '乱马½',
              granularity: 'series',
              season_number: null,
              season_folder_id: '',
              season_folder_name: '',
              requires_approval: true,
              has_connector_cluster: true,
              summary:
                '整部完结（3 季 / 34 集） · 同源连接词拆分（待确认命名，建议 喵萌奶茶屋&LoliHouse）',
            },
          ],
        }}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText('乱马½')).toBeInTheDocument();
    expect(screen.getByText('降级审批')).toBeInTheDocument();
    expect(
      screen.getByText(
        '整部完结（3 季 / 34 集） · 同源连接词拆分（待确认命名，建议 喵萌奶茶屋&LoliHouse）'
      )
    ).toBeInTheDocument();
  });

  it('handles malformed non-array candidates and errors gracefully without crashing', () => {
    const malformedReport = {
      ...BASE_REPORT,
      candidates: null as unknown as RuleEvalReport['candidates'],
      errors: undefined as unknown as RuleEvalReport['errors'],
    };

    render(<RulePreviewModal report={malformedReport} onClose={vi.fn()} />);
    expect(screen.getByText('当前暂无满足完结与多版本齐集条件的条目')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
