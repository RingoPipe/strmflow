import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { CarrierSummary } from '../../utils/streamCalibration';
import { StreamPolicyField } from './StreamPolicyFieldView';
import type {
  DedupeWriteStreamPolicyProps,
  MetaDownloadStreamPolicyProps,
  MetaUploadStreamPolicyProps,
  TreePullStreamPolicyProps,
} from './streamPolicyTypes';
import { TooltipProvider } from '../ui/Tooltip';

const poolCarrier: CarrierSummary = {
  accountCount: 4,
  projectCount: 2,
  isPool: true,
  poolName: '主号池',
};

const singleCarrier: CarrierSummary = {
  accountCount: 1,
  projectCount: 1,
  isPool: false,
  poolName: '',
};

function makeTreePullProps(
  overrides: Partial<TreePullStreamPolicyProps> = {}
): TreePullStreamPolicyProps {
  return {
    mode: 'tree_pull',
    label: '目录树拉取并发',
    tip: '控制目录树拉取流数',
    carrier: poolCarrier,
    concurrencyMode: 'auto',
    concurrency: 12,
    streamCap: 0,
    calibratedAt: null,
    totalNodesLabel: '12,000',
    busy: false,
    onModeChange: vi.fn(),
    onConcurrencyChange: vi.fn(),
    onStreamCapChange: vi.fn(),
    onResetLock: vi.fn(),
    onContinueCalibrate: vi.fn(),
    onRecalibrate: vi.fn(),
    ...overrides,
  };
}

function makeMetaDownloadProps(
  overrides: Partial<MetaDownloadStreamPolicyProps> = {}
): MetaDownloadStreamPolicyProps {
  return {
    mode: 'meta_stream',
    direction: 'download',
    label: '元数据下载并发',
    carrier: poolCarrier,
    isLocalMount: false,
    streams: 0,
    streamCap: 0,
    onStreamsChange: vi.fn(),
    onStreamCapChange: vi.fn(),
    ...overrides,
  };
}

function makeMetaUploadProps(
  overrides: Partial<MetaUploadStreamPolicyProps> = {}
): MetaUploadStreamPolicyProps {
  return {
    mode: 'meta_stream',
    direction: 'upload',
    label: '元数据上传并发',
    writableCount: 3,
    streams: 0,
    streamCap: 0,
    onStreamsChange: vi.fn(),
    onStreamCapChange: vi.fn(),
    ...overrides,
  };
}

function makeDedupeWriteProps(
  overrides: Partial<DedupeWriteStreamPolicyProps> = {}
): DedupeWriteStreamPolicyProps {
  return {
    mode: 'dedupe_write',
    label: '云端清理并发',
    writableCount: 2,
    concurrency: 0,
    allowOverCap: false,
    writeSourceDesc: '写池：主号池（2 可写）',
    writeBlocked: false,
    onConcurrencyChange: vi.fn(),
    onAllowOverCapChange: vi.fn(),
    ...overrides,
  };
}

describe('StreamPolicyField', () => {
  describe('tree_pull mode', () => {
    it('renders floor-locked calibration actions and triggers callbacks', async () => {
      const user = userEvent.setup();
      const props = makeTreePullProps();

      render(
        <TooltipProvider>
          <StreamPolicyField {...props} />
        </TooltipProvider>
      );

      expect(screen.getByText(/保底生效/)).toBeInTheDocument();
      expect(screen.getByText(/主号池（4 号 · 2 项目）/)).toBeInTheDocument();
      expect(screen.getByText(/约 12,000 节点/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '继续探顶' }));
      expect(props.onContinueCalibrate).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '重置锁定' }));
      expect(props.onResetLock).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '从头重校' }));
      expect(props.onRecalibrate).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(props.onModeChange).toHaveBeenCalledWith('manual', 12);
    });

    it('renders finalized calibration state and disables calibration triggers when busy', () => {
      const props = makeTreePullProps({
        calibratedAt: '2026-01-01T12:00:00Z',
        busy: true,
      });

      render(<StreamPolicyField {...props} />);

      expect(screen.getByText(/已锁定/)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: '继续探顶' })).not.toBeInTheDocument();
      expect(screen.getByRole('button', { name: '重新校对' })).toBeDisabled();
      expect(screen.getByRole('button', { name: '重置锁定' })).toBeEnabled();
    });

    it('supports manual input, custom cap toggle, and hard-cap clamping', async () => {
      const user = userEvent.setup();
      const onConcurrencyChange = vi.fn();
      const onStreamCapChange = vi.fn();

      const { rerender } = render(
        <StreamPolicyField
          {...makeTreePullProps({
            carrier: singleCarrier,
            concurrencyMode: 'manual',
            concurrency: 10,
            streamCap: 0,
            onConcurrencyChange,
            onStreamCapChange,
          })}
        />
      );

      const manualInput = screen.getByLabelText('手动指定拉取流数');
      fireEvent.change(manualInput, { target: { value: '14' } });
      expect(onConcurrencyChange).toHaveBeenCalledWith(14);

      await user.click(screen.getByRole('button', { name: /高级上限/ }));
      const capCheckbox = screen.getByRole('checkbox', { name: '自定义流上限' });
      await user.click(capCheckbox);
      expect(onStreamCapChange).toHaveBeenCalledWith(16);

      rerender(
        <StreamPolicyField
          {...makeTreePullProps({
            carrier: singleCarrier,
            concurrencyMode: 'manual',
            concurrency: 10,
            streamCap: 20,
            onConcurrencyChange,
            onStreamCapChange,
          })}
        />
      );

      const capInput = screen.getByLabelText('自定义拉取流上限');
      fireEvent.change(capInput, { target: { value: '999' } });
      expect(onStreamCapChange).toHaveBeenCalledWith(36);
      expect(screen.getByText(/高于推荐上限 16 流/)).toBeInTheDocument();
    });

    it('renders uncalibrated prompt when concurrency is 0 in auto mode', () => {
      render(<StreamPolicyField {...makeTreePullProps({ concurrency: 0 })} />);
      expect(screen.getByText(/待首次探顶/)).toBeInTheDocument();
    });
  });

  describe('meta_stream download mode', () => {
    it('hides cap toggle and shows local-mount hint when isLocalMount is true', async () => {
      const user = userEvent.setup();
      const props = makeMetaDownloadProps({ isLocalMount: true, streams: 0 });
      render(<StreamPolicyField {...props} />);

      expect(screen.getByText(/当前自动/)).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /高级上限/ })).not.toBeInTheDocument();
      expect(screen.getByText(/本地挂载复制默认 4 流/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(props.onStreamsChange).toHaveBeenCalledWith(4);
    });

    it('switches between auto and manual modes and auto-expands cap when streamCap > 0', async () => {
      const user = userEvent.setup();
      const props = makeMetaDownloadProps({ streams: 0, streamCap: 0 });
      const { rerender } = render(<StreamPolicyField {...props} />);

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(props.onStreamsChange).toHaveBeenCalledWith(24);

      rerender(<StreamPolicyField {...props} streams={40} streamCap={48} />);
      expect(screen.getByLabelText('手动指定下载流数')).toHaveValue(40);
      expect(screen.getByRole('spinbutton', { name: '自定义下载流上限' })).toHaveValue(48);
      expect(screen.getByText(/高于推荐上限 32 流/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '自动适配' }));
      expect(props.onStreamsChange).toHaveBeenCalledWith(0);
    });
  });

  describe('meta_stream upload mode', () => {
    it('renders writable carrier summary and supports manual and custom cap edits', async () => {
      const user = userEvent.setup();
      const props = makeMetaUploadProps({ writableCount: 2, streams: 0, streamCap: 0 });
      const { rerender } = render(<StreamPolicyField {...props} />);

      expect(screen.getByText(/可写载体：约/)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(props.onStreamsChange).toHaveBeenCalledWith(6);

      rerender(<StreamPolicyField {...props} streams={10} streamCap={12} />);
      expect(screen.getByLabelText('手动指定上传流数')).toHaveValue(10);
      expect(screen.getByRole('spinbutton', { name: '自定义上传流上限' })).toHaveValue(12);
      expect(screen.getByText(/共享盘写锁上限/)).toBeInTheDocument();
    });
  });

  describe('dedupe_write mode', () => {
    it('renders poolSelector, allowOverCap toggle, warnings, and writeBlocked styling', async () => {
      const user = userEvent.setup();
      const props = makeDedupeWriteProps({
        writableCount: 1,
        concurrency: 7,
        allowOverCap: false,
        writeBlocked: true,
        poolSelector: <div data-testid="custom-pool-selector">号池选择器</div>,
      });

      const { rerender } = render(<StreamPolicyField {...props} />);

      expect(screen.getByTestId('custom-pool-selector')).toBeInTheDocument();
      expect(screen.getByText(/超过当前上限 6 流/)).toBeInTheDocument();
      expect(screen.getByText(/写池：主号池（2 可写）/)).toHaveClass('text-ink-warning');

      await user.click(screen.getByRole('button', { name: /高级上限/ }));
      const allowCheckbox = screen.getByRole('checkbox', {
        name: /允许超过推荐上限（最高 8 流）/,
      });
      await user.click(allowCheckbox);
      expect(props.onAllowOverCapChange).toHaveBeenCalledWith(true);

      rerender(<StreamPolicyField {...props} allowOverCap={true} writeBlocked={false} />);
      expect(screen.getByText(/高于推荐上限 6 流易触发共享盘写锁冲突或退避/)).toBeInTheDocument();
      expect(screen.getByText(/写池：主号池（2 可写）/)).toHaveClass('text-ink-muted');
    });

    it('auto-expands advanced cap when allowOverCap becomes true and supports manual toggle', async () => {
      const user = userEvent.setup();
      const props = makeDedupeWriteProps({ allowOverCap: false });
      const { rerender } = render(<StreamPolicyField {...props} />);

      const capToggle = screen.getByRole('button', { name: /高级上限/ });
      expect(capToggle).toHaveAttribute('aria-expanded', 'false');
      expect(screen.queryByRole('checkbox', { name: /允许超过推荐上限/ })).not.toBeInTheDocument();

      rerender(<StreamPolicyField {...props} allowOverCap={true} />);
      expect(capToggle).toHaveAttribute('aria-expanded', 'true');
      expect(screen.getByRole('checkbox', { name: /允许超过推荐上限/ })).toBeChecked();

      rerender(<StreamPolicyField {...props} allowOverCap={false} />);
      expect(capToggle).toHaveAttribute('aria-expanded', 'true');

      await user.click(capToggle);
      expect(capToggle).toHaveAttribute('aria-expanded', 'false');
      expect(screen.queryByRole('checkbox', { name: /允许超过推荐上限/ })).not.toBeInTheDocument();
    });
  });

  describe('accessibility', () => {
    it('has zero axe-core violations across all four modes', async () => {
      const { container } = render(
        <TooltipProvider>
          <main>
            <h1>流控策略配置</h1>
            <StreamPolicyField
              {...makeTreePullProps({ concurrencyMode: 'manual', streamCap: 24 })}
            />
            <StreamPolicyField {...makeMetaDownloadProps({ streams: 12, streamCap: 32 })} />
            <StreamPolicyField {...makeMetaUploadProps({ streams: 6, streamCap: 10 })} />
            <StreamPolicyField {...makeDedupeWriteProps({ concurrency: 5, allowOverCap: true })} />
          </main>
        </TooltipProvider>
      );

      const results = await axe.run(container, {
        rules: { 'color-contrast': { enabled: false } },
      });
      expect(results.violations).toEqual([]);
    });
  });
});
