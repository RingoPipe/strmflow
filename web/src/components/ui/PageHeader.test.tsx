import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { PageHeader } from './PageHeader';

describe('PageHeader', () => {
  it('renders title, count, meta, description, actions, and passes axe audit', async () => {
    const { container } = render(
      <PageHeader
        title="同步任务"
        count={18}
        meta={<span>活跃 4</span>}
        description="按目录映射同步云盘 STRM"
        actions={<button type="button">新建任务</button>}
        className="mb-2"
      />
    );

    expect(screen.getByRole('heading', { level: 1, name: '同步任务' })).toBeInTheDocument();
    expect(screen.getByText('18')).toBeInTheDocument();
    expect(screen.getByText('活跃 4')).toBeInTheDocument();
    expect(screen.getByText('按目录映射同步云盘 STRM')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新建任务' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false }, 'heading-order': { enabled: true } },
    });
    expect(results.violations).toEqual([]);
  });

  it('omits optional slots when not provided', () => {
    render(<PageHeader title="仪表盘" />);
    expect(screen.getByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });

  it('renders zero numeric count, string count, ReactNode description, and custom className', () => {
    const { rerender } = render(
      <PageHeader
        title="告警日志"
        count={0}
        description={
          <span>
            最近 <strong>24 小时</strong>无错误
          </span>
        }
        className="pt-2"
      />
    );

    const header = screen.getByTestId('page-header');
    expect(header).toHaveClass('pt-2');
    expect(screen.getByText('0')).toBeInTheDocument();
    expect(screen.getByText('24 小时')).toBeInTheDocument();

    rerender(<PageHeader title="告警日志" count="3 / 10" />);
    expect(screen.getByText('3 / 10')).toBeInTheDocument();
  });
});
