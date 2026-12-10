import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { ExecutionSummaryCards } from './ExecutionSummaryCards';

describe('ExecutionSummaryCards', () => {
  it('renders all four summary metrics with optional hidden empty and GC annotations', async () => {
    const { container } = render(
      <ExecutionSummaryCards
        summaryStats={{
          effectiveCount: 12,
          hiddenEmptyCount: 5,
          created: 1234,
          updated: 42,
          deleted: 18,
          gc: 9,
        }}
      />
    );

    expect(screen.getByText('有效执行批次')).toBeInTheDocument();
    expect(screen.getByText('12')).toBeInTheDocument();
    expect(screen.getByText('已折叠 5 条空跑')).toBeInTheDocument();

    expect(screen.getByText('累计新增 STRM')).toBeInTheDocument();
    expect(screen.getByText(`+${(1234).toLocaleString()}`)).toBeInTheDocument();

    expect(screen.getByText('累计更新 / 重写')).toBeInTheDocument();
    expect(screen.getByText('~42')).toBeInTheDocument();

    expect(screen.getByText('累计删除与回收')).toBeInTheDocument();
    expect(screen.getByText('-18')).toBeInTheDocument();
    expect(screen.getByText('GC 9 元数据')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('omits hidden-empty and GC annotations when their counts are zero', () => {
    render(
      <ExecutionSummaryCards
        summaryStats={{
          effectiveCount: 0,
          hiddenEmptyCount: 0,
          created: 0,
          updated: 0,
          deleted: 0,
          gc: 0,
        }}
      />
    );

    expect(screen.getByText('0')).toBeInTheDocument();
    expect(screen.getByText('+0')).toBeInTheDocument();
    expect(screen.getByText('~0')).toBeInTheDocument();
    expect(screen.getByText('-0')).toBeInTheDocument();
    expect(screen.queryByText(/已折叠/)).not.toBeInTheDocument();
    expect(screen.queryByText(/GC/)).not.toBeInTheDocument();
  });
});
