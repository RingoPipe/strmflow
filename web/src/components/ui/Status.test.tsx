import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { StatusDot } from './Status';

describe('StatusDot', () => {
  it('renders distinct non-color icons for active and inactive states and optional statusText', async () => {
    const { container, rerender } = render(
      <StatusDot on={true} label="Emby 1" statusText="在线" />
    );

    expect(container.querySelector('[data-status-icon="on"]')).toHaveAttribute(
      'aria-hidden',
      'true'
    );
    expect(container.querySelector('[data-status-icon="off"]')).toBeNull();
    expect(screen.getByText('Emby 1')).toBeInTheDocument();
    expect(screen.getByText('· 在线')).toBeInTheDocument();

    rerender(<StatusDot on={false} label="Emby 0" statusText="未连接" />);
    expect(container.querySelector('[data-status-icon="off"]')).toHaveAttribute(
      'aria-hidden',
      'true'
    );
    expect(container.querySelector('[data-status-icon="on"]')).toBeNull();
    expect(screen.getByText('Emby 0')).toBeInTheDocument();
    expect(screen.getByText('· 未连接')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('supports sr-only statusText via statusTextHidden', () => {
    render(<StatusDot on={false} statusText="已停用" statusTextHidden />);
    const hiddenText = screen.getByText('已停用');
    expect(hiddenText).toHaveClass('sr-only');
  });

  it('exposes polite role=status when live is enabled and omits live attributes by default', () => {
    const { rerender } = render(<StatusDot on={false} label="连接中" />);
    expect(screen.queryByRole('status')).not.toBeInTheDocument();

    rerender(<StatusDot on={false} label="连接中" live />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveAttribute('aria-atomic', 'true');
    expect(status).toHaveTextContent('连接中');

    rerender(<StatusDot on={true} label="SSE 实时流在线" live />);
    expect(screen.getByRole('status')).toHaveTextContent('SSE 实时流在线');
  });
});
