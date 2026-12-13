import { createRef } from 'react';
import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { ScrollableTable } from './ScrollableTable';

describe('ScrollableTable', () => {
  it('renders a keyboard-focusable region, sr-only caption, ref forwarding, and passes axe audit', async () => {
    const scrollRef = createRef<HTMLDivElement>();
    const { container } = render(
      <ScrollableTable ref={scrollRef} label="同步任务列表" tableClassName="w-full text-sm">
        <thead>
          <tr>
            <th scope="col">名称</th>
            <th scope="col">状态</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>电影库</td>
            <td>正常</td>
          </tr>
        </tbody>
      </ScrollableTable>
    );

    const region = screen.getByRole('region', { name: '同步任务列表' });
    expect(region).toHaveAttribute('tabindex', '0');
    expect(scrollRef.current).toBe(region);

    const table = screen.getByRole('table', { name: '同步任务列表' });
    expect(table).toBeInTheDocument();
    const caption = table.querySelector('caption');
    expect(caption).toHaveTextContent('同步任务列表');
    expect(caption).toHaveClass('sr-only');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports custom caption text separate from region label', () => {
    render(
      <ScrollableTable label="告警列表" caption="最近 24 小时系统告警">
        <thead>
          <tr>
            <th scope="col">时间</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>12:00</td>
          </tr>
        </tbody>
      </ScrollableTable>
    );

    expect(screen.getByRole('region', { name: '告警列表' })).toBeInTheDocument();
    expect(screen.getByRole('table', { name: '最近 24 小时系统告警' })).toBeInTheDocument();
  });
});
