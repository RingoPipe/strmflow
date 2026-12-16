import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { AlertBanner } from './AlertBanner';

describe('AlertBanner', () => {
  it('renders danger variant with role="alert" by default', async () => {
    const { container } = render(
      <AlertBanner variant="danger">授权凭证已失效，请重新授权</AlertBanner>
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('授权凭证已失效，请重新授权');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders warning and info variants with role="status" by default and supports live="off"', () => {
    const { rerender } = render(<AlertBanner variant="warning">存在配置偏移</AlertBanner>);

    const warningStatus = screen.getByRole('status');
    expect(warningStatus).toHaveTextContent('存在配置偏移');

    rerender(<AlertBanner variant="info">正在后台同步</AlertBanner>);
    const infoStatus = screen.getByRole('status');
    expect(infoStatus).toHaveTextContent('正在后台同步');

    rerender(
      <AlertBanner variant="info" live="off">
        静态提示信息
      </AlertBanner>
    );
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByText('静态提示信息')).toBeInTheDocument();
  });

  it('allows overriding live politeness and renders heading, bulleted items, and action slot', () => {
    render(
      <AlertBanner
        variant="warning"
        live="assertive"
        heading="检测到 2 项异常"
        items={['Drive A 权限不足', 'Drive B 触发限流']}
        action={<button type="button">重试</button>}
      />
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('检测到 2 项异常');
    expect(screen.getAllByRole('listitem')).toHaveLength(2);
    expect(screen.getByText('Drive A 权限不足')).toBeInTheDocument();
    expect(screen.getByText('Drive B 触发限流')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重试' })).toBeInTheDocument();
  });
});
