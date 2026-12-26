import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { NotifyMetricsStrip } from './NotifyMetricsStrip';

describe('NotifyMetricsStrip', () => {
  it('renders zero-state channel and webhook counts accurately', async () => {
    const { container } = render(
      <NotifyMetricsStrip
        activeChannels={0}
        enabledWebhooks={0}
        totalWebhooks={0}
        channelHealthStates={['idle', 'idle', 'idle']}
      />
    );

    expect(screen.getByText('已启用消息通道')).toBeInTheDocument();
    expect(screen.getByText('/ 3')).toBeInTheDocument();
    expect(screen.getByText('下游业务 Webhook')).toBeInTheDocument();
    expect(screen.getByText('/ 0')).toBeInTheDocument();
    expect(screen.getByText('共 0 个活跃目标')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders active target totals and mixed health matrix states', () => {
    render(
      <NotifyMetricsStrip
        activeChannels={2}
        enabledWebhooks={3}
        totalWebhooks={5}
        channelHealthStates={['ok', 'ok', 'idle', 'ok', 'fail']}
      />
    );

    expect(screen.getByText('/ 5')).toBeInTheDocument();
    expect(screen.getByText('共 5 个活跃目标')).toBeInTheDocument();
    expect(screen.getByLabelText(/通道与端点就绪状态/)).toBeInTheDocument();
  });
});
