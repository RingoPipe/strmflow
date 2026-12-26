import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { CarrierSummary } from '../../utils/streamCalibration';
import { TooltipProvider } from '../ui/Tooltip';
import { DedupeWritePolicySection } from './DedupeWritePolicySection';
import { MetaDownloadPolicySection } from './MetaDownloadPolicySection';
import { MetaUploadPolicySection } from './MetaUploadPolicySection';
import { StreamPolicyField } from './StreamPolicyFieldView';
import { TreePullPolicySection } from './TreePullPolicySection';

const singleCarrier: CarrierSummary = {
  accountCount: 1,
  projectCount: 1,
  isPool: false,
  poolName: '',
};

const poolCarrier: CarrierSummary = {
  accountCount: 4,
  projectCount: 2,
  isPool: true,
  poolName: '影音号池',
};

describe('StreamPolicySections', () => {
  describe('TreePullPolicySection', () => {
    it('renders uncalibrated state and omits totalNodesLabel when not provided', () => {
      render(
        <TooltipProvider>
          <TreePullPolicySection
            mode="tree_pull"
            label="目录树拉取"
            carrier={singleCarrier}
            concurrencyMode="auto"
            concurrency={0}
            streamCap={0}
            busy={false}
            capOpen={false}
            onToggleCap={vi.fn()}
            onModeChange={vi.fn()}
            onConcurrencyChange={vi.fn()}
            onStreamCapChange={vi.fn()}
            onResetLock={vi.fn()}
            onContinueCalibrate={vi.fn()}
            onRecalibrate={vi.fn()}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/待首次探顶/)).toBeInTheDocument();
      expect(screen.getByText(/单账号（1 号 · 1 项目）/)).toBeInTheDocument();
      expect(screen.queryByText(/节点/)).not.toBeInTheDocument();
    });

    it('renders finalized state with calibration timestamp tooltip and supports switching back to auto', async () => {
      const user = userEvent.setup();
      const onModeChange = vi.fn();
      const onRecalibrate = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <TreePullPolicySection
            mode="tree_pull"
            label="目录树拉取"
            carrier={poolCarrier}
            concurrencyMode="auto"
            concurrency={16}
            streamCap={0}
            calibratedAt="2026-02-01T08:00:00Z"
            totalNodesLabel="50,000"
            busy={false}
            capOpen={true}
            onToggleCap={vi.fn()}
            onModeChange={onModeChange}
            onConcurrencyChange={vi.fn()}
            onStreamCapChange={vi.fn()}
            onResetLock={vi.fn()}
            onContinueCalibrate={vi.fn()}
            onRecalibrate={onRecalibrate}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/已锁定/)).toBeInTheDocument();
      expect(screen.getByText(/约 50,000 节点/)).toBeInTheDocument();
      expect(screen.getByTitle(/校对于/)).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: '自定义流上限' })).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '重新校对' }));
      expect(onRecalibrate).toHaveBeenCalledTimes(1);

      rerender(
        <TooltipProvider>
          <TreePullPolicySection
            mode="tree_pull"
            label="目录树拉取"
            carrier={poolCarrier}
            concurrencyMode="manual"
            concurrency={14}
            streamCap={0}
            busy={false}
            capOpen={false}
            onToggleCap={vi.fn()}
            onModeChange={onModeChange}
            onConcurrencyChange={vi.fn()}
            onStreamCapChange={vi.fn()}
            onResetLock={vi.fn()}
            onContinueCalibrate={vi.fn()}
            onRecalibrate={onRecalibrate}
          />
        </TooltipProvider>
      );

      await user.click(screen.getByRole('button', { name: '自动探顶' }));
      expect(onModeChange).toHaveBeenCalledWith('auto', 14);
    });

    it('disables calibration buttons when busy in unfinalized mode and omits tooltip when finalized by cap', () => {
      const { rerender } = render(
        <TooltipProvider>
          <TreePullPolicySection
            mode="tree_pull"
            label="目录树拉取"
            carrier={poolCarrier}
            concurrencyMode="auto"
            concurrency={12}
            streamCap={0}
            busy={true}
            capOpen={false}
            onToggleCap={vi.fn()}
            onModeChange={vi.fn()}
            onConcurrencyChange={vi.fn()}
            onStreamCapChange={vi.fn()}
            onResetLock={vi.fn()}
            onContinueCalibrate={vi.fn()}
            onRecalibrate={vi.fn()}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('button', { name: '继续探顶' })).toBeDisabled();
      expect(screen.getByRole('button', { name: '从头重校' })).toBeDisabled();
      expect(screen.getByRole('button', { name: '重置锁定' })).toBeEnabled();

      rerender(
        <TooltipProvider>
          <TreePullPolicySection
            mode="tree_pull"
            label="目录树拉取"
            carrier={singleCarrier}
            concurrencyMode="auto"
            concurrency={16}
            streamCap={24}
            busy={false}
            capOpen={true}
            onToggleCap={vi.fn()}
            onModeChange={vi.fn()}
            onConcurrencyChange={vi.fn()}
            onStreamCapChange={vi.fn()}
            onResetLock={vi.fn()}
            onContinueCalibrate={vi.fn()}
            onRecalibrate={vi.fn()}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/保底生效/)).toBeInTheDocument();
      expect(screen.queryByTitle(/校对于/)).not.toBeInTheDocument();
      expect(screen.getByRole('status')).toHaveTextContent('高于推荐上限 16 流');
    });
  });

  describe('MetaDownloadPolicySection', () => {
    it('hides custom cap controls in local mount mode even when capOpen is true and shows cloud controls otherwise', async () => {
      const user = userEvent.setup();
      const onStreamsChange = vi.fn();
      const onStreamCapChange = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <MetaDownloadPolicySection
            mode="meta_stream"
            direction="download"
            label="元数据下载"
            carrier={singleCarrier}
            isLocalMount={true}
            streams={6}
            streamCap={0}
            capOpen={true}
            onToggleCap={vi.fn()}
            onStreamsChange={onStreamsChange}
            onStreamCapChange={onStreamCapChange}
          />
        </TooltipProvider>
      );

      expect(screen.queryByRole('checkbox', { name: '自定义下载流上限' })).not.toBeInTheDocument();
      expect(screen.queryByText(/均摊/)).not.toBeInTheDocument();
      expect(screen.getByRole('spinbutton', { name: '手动指定下载流数' })).toHaveValue(6);

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(onStreamsChange).toHaveBeenLastCalledWith(6);

      rerender(
        <TooltipProvider>
          <MetaDownloadPolicySection
            mode="meta_stream"
            direction="download"
            label="元数据下载"
            carrier={poolCarrier}
            isLocalMount={false}
            streams={0}
            streamCap={40}
            capOpen={true}
            onToggleCap={vi.fn()}
            onStreamsChange={onStreamsChange}
            onStreamCapChange={onStreamCapChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/均摊/)).toBeInTheDocument();
      const capInput = screen.getByRole('spinbutton', { name: '自定义下载流上限' });
      fireEvent.change(capInput, { target: { value: '50' } });
      expect(onStreamCapChange).toHaveBeenCalledWith(50);
    });
  });

  describe('MetaUploadPolicySection', () => {
    it('clamps writableCount to 1, displays auto summary, and supports manual, auto, and cap edits', async () => {
      const user = userEvent.setup();
      const onStreamsChange = vi.fn();
      const onStreamCapChange = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <MetaUploadPolicySection
            mode="meta_stream"
            direction="upload"
            label="元数据上传"
            writableCount={0}
            streams={0}
            streamCap={0}
            capOpen={true}
            onToggleCap={vi.fn()}
            onStreamsChange={onStreamsChange}
            onStreamCapChange={onStreamCapChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/可写载体：约/)).toBeInTheDocument();
      expect(screen.getByText(/当前自动/)).toBeInTheDocument();

      const capBtn = screen.getByRole('button', { name: /高级上限/ });
      const controlsId = capBtn.getAttribute('aria-controls');
      expect(controlsId).toBeTruthy();
      expect(document.getElementById(controlsId!)).toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(onStreamsChange).toHaveBeenCalledWith(4);

      await user.click(screen.getByRole('checkbox', { name: '自定义上传流上限' }));
      expect(onStreamCapChange).toHaveBeenCalledWith(6);

      rerender(
        <TooltipProvider>
          <MetaUploadPolicySection
            mode="meta_stream"
            direction="upload"
            label="元数据上传"
            writableCount={2}
            streams={7}
            streamCap={10}
            capOpen={true}
            onToggleCap={vi.fn()}
            onStreamsChange={onStreamsChange}
            onStreamCapChange={onStreamCapChange}
          />
        </TooltipProvider>
      );

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(onStreamsChange).toHaveBeenLastCalledWith(7);

      fireEvent.change(screen.getByRole('spinbutton', { name: '手动指定上传流数' }), {
        target: { value: '9' },
      });
      expect(onStreamsChange).toHaveBeenLastCalledWith(9);

      await user.click(screen.getByRole('button', { name: '自动适配' }));
      expect(onStreamsChange).toHaveBeenLastCalledWith(0);
    });
  });

  describe('DedupeWritePolicySection', () => {
    it('renders auto write summary, switches between auto/manual, edits manual value, and updates allowOverCap', async () => {
      const user = userEvent.setup();
      const onConcurrencyChange = vi.fn();
      const onAllowOverCapChange = vi.fn();

      const { rerender } = render(
        <TooltipProvider>
          <DedupeWritePolicySection
            mode="dedupe_write"
            label="云端去重写入"
            writableCount={3}
            concurrency={0}
            allowOverCap={false}
            writeSourceDesc="写池：主池（3 可写）"
            writeBlocked={false}
            capOpen={true}
            onToggleCap={vi.fn()}
            onConcurrencyChange={onConcurrencyChange}
            onAllowOverCapChange={onAllowOverCapChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByText(/当前自动/)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(onConcurrencyChange).toHaveBeenCalledWith(6);

      await user.click(screen.getByRole('checkbox', { name: /允许超过推荐上限/ }));
      expect(onAllowOverCapChange).toHaveBeenCalledWith(true);

      rerender(
        <TooltipProvider>
          <DedupeWritePolicySection
            mode="dedupe_write"
            label="云端去重写入"
            writableCount={1}
            concurrency={10}
            allowOverCap={true}
            writeSourceDesc="写池：只读锁定"
            writeBlocked={true}
            capOpen={true}
            onToggleCap={vi.fn()}
            onConcurrencyChange={onConcurrencyChange}
            onAllowOverCapChange={onAllowOverCapChange}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('status')).toHaveTextContent('超过硬上限 8 流');
      expect(screen.getByText(/写池：只读锁定/)).toHaveClass('text-ink-warning');

      await user.click(screen.getByRole('button', { name: '手动指定' }));
      expect(onConcurrencyChange).toHaveBeenLastCalledWith(10);

      fireEvent.change(screen.getByRole('spinbutton', { name: '手动指定写入流数' }), {
        target: { value: '5' },
      });
      expect(onConcurrencyChange).toHaveBeenLastCalledWith(5);

      await user.click(screen.getByRole('button', { name: '自动适配' }));
      expect(onConcurrencyChange).toHaveBeenLastCalledWith(0);
    });
  });

  describe('StreamPolicyFieldView cap auto-expand & accessibility', () => {
    it('auto-expands advanced cap section when cap override becomes active after initial render', () => {
      const { rerender } = render(
        <TooltipProvider>
          <StreamPolicyField
            mode="meta_stream"
            direction="upload"
            label="元数据上传"
            writableCount={2}
            streams={0}
            streamCap={0}
            onStreamsChange={vi.fn()}
            onStreamCapChange={vi.fn()}
          />
        </TooltipProvider>
      );

      expect(screen.queryByRole('checkbox', { name: '自定义上传流上限' })).not.toBeInTheDocument();

      rerender(
        <TooltipProvider>
          <StreamPolicyField
            mode="meta_stream"
            direction="upload"
            label="元数据上传"
            writableCount={2}
            streams={0}
            streamCap={10}
            onStreamsChange={vi.fn()}
            onStreamCapChange={vi.fn()}
          />
        </TooltipProvider>
      );

      expect(screen.getByRole('checkbox', { name: '自定义上传流上限' })).toBeChecked();
      expect(screen.getByRole('spinbutton', { name: '自定义上传流上限' })).toHaveValue(10);
    });

    it('has zero axe-core violations across all four decomposed sections', async () => {
      const { container } = render(
        <TooltipProvider>
          <main>
            <h1>流控分段组件</h1>
            <TreePullPolicySection
              mode="tree_pull"
              label="目录树拉取"
              carrier={poolCarrier}
              concurrencyMode="manual"
              concurrency={12}
              streamCap={24}
              busy={false}
              capOpen={true}
              onToggleCap={vi.fn()}
              onModeChange={vi.fn()}
              onConcurrencyChange={vi.fn()}
              onStreamCapChange={vi.fn()}
              onResetLock={vi.fn()}
              onContinueCalibrate={vi.fn()}
              onRecalibrate={vi.fn()}
            />
            <MetaDownloadPolicySection
              mode="meta_stream"
              direction="download"
              label="元数据下载"
              carrier={poolCarrier}
              isLocalMount={false}
              streams={10}
              streamCap={32}
              capOpen={true}
              onToggleCap={vi.fn()}
              onStreamsChange={vi.fn()}
              onStreamCapChange={vi.fn()}
            />
            <MetaUploadPolicySection
              mode="meta_stream"
              direction="upload"
              label="元数据上传"
              writableCount={2}
              streams={6}
              streamCap={12}
              capOpen={true}
              onToggleCap={vi.fn()}
              onStreamsChange={vi.fn()}
              onStreamCapChange={vi.fn()}
            />
            <DedupeWritePolicySection
              mode="dedupe_write"
              label="云端去重写入"
              writableCount={2}
              concurrency={6}
              allowOverCap={true}
              writeSourceDesc="写池：主池"
              writeBlocked={false}
              capOpen={true}
              onToggleCap={vi.fn()}
              onConcurrencyChange={vi.fn()}
              onAllowOverCapChange={vi.fn()}
            />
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
