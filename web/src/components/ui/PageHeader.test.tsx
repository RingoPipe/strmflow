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
});
