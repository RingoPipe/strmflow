import { describe, expect, it } from 'vitest';
import type { CarrierSummary } from '../../utils/streamCalibration';
import {
  clampCustomStreamCap,
  computeDedupeWritePolicy,
  computeMetaDownloadPolicy,
  computeMetaUploadPolicy,
  computeTreePullPolicy,
  formatCarrierCaption,
  hasActiveStreamCapOverride,
  parsePositiveStreamInput,
} from './streamPolicyHelpers';
import type { StreamPolicyFieldProps } from './streamPolicyTypes';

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
  poolName: '主号池',
};

describe('streamPolicyHelpers', () => {
  it('formats carrier captions for single account and pool carriers', () => {
    expect(formatCarrierCaption(singleCarrier)).toBe('单账号（1 号 · 1 项目）');
    expect(formatCarrierCaption(poolCarrier)).toBe('主号池（4 号 · 2 项目）');
  });

  it('parses positive stream inputs and clamps custom caps to [1, hardCap]', () => {
    expect(parsePositiveStreamInput('12')).toBe(12);
    expect(parsePositiveStreamInput('1')).toBe(1);
    expect(parsePositiveStreamInput('0')).toBe(1);
    expect(parsePositiveStreamInput('-5')).toBe(1);
    expect(parsePositiveStreamInput('')).toBe(1);
    expect(parsePositiveStreamInput('   ')).toBe(1);
    expect(parsePositiveStreamInput('abc')).toBe(1);
    expect(parsePositiveStreamInput('NaN')).toBe(1);

    expect(clampCustomStreamCap('20', 36)).toBe(20);
    expect(clampCustomStreamCap('1', 36)).toBe(1);
    expect(clampCustomStreamCap('36', 36)).toBe(36);
    expect(clampCustomStreamCap('37', 36)).toBe(36);
    expect(clampCustomStreamCap('999', 36)).toBe(36);
    expect(clampCustomStreamCap('0', 36)).toBe(1);
    expect(clampCustomStreamCap('-8', 36)).toBe(1);
    expect(clampCustomStreamCap('', 36)).toBe(1);
    expect(clampCustomStreamCap('not-a-num', 36)).toBe(1);
    expect(clampCustomStreamCap('10', 0)).toBe(1);
  });

  it('detects active cap overrides across policy modes', () => {
    const dedupeOff: StreamPolicyFieldProps = {
      mode: 'dedupe_write',
      label: '写入并发',
      writableCount: 2,
      concurrency: 0,
      allowOverCap: false,
      writeSourceDesc: '当前池',
      writeBlocked: false,
      onConcurrencyChange: () => {},
      onAllowOverCapChange: () => {},
    };
    const treePullOff: StreamPolicyFieldProps = {
      mode: 'tree_pull',
      label: '拉取并发',
      carrier: singleCarrier,
      concurrencyMode: 'auto',
      concurrency: 0,
      streamCap: 0,
      onModeChange: () => {},
      onConcurrencyChange: () => {},
      onStreamCapChange: () => {},
      onResetLock: () => {},
      onContinueCalibrate: () => {},
      onRecalibrate: () => {},
    };
    const downloadOff: StreamPolicyFieldProps = {
      mode: 'meta_stream',
      direction: 'download',
      label: '下载并发',
      carrier: singleCarrier,
      isLocalMount: false,
      streams: 0,
      streamCap: 0,
      onStreamsChange: () => {},
      onStreamCapChange: () => {},
    };
    const uploadCustom: StreamPolicyFieldProps = {
      mode: 'meta_stream',
      direction: 'upload',
      label: '上传并发',
      writableCount: 2,
      streams: 0,
      streamCap: 10,
      onStreamsChange: () => {},
      onStreamCapChange: () => {},
    };

    expect(hasActiveStreamCapOverride(dedupeOff)).toBe(false);
    expect(hasActiveStreamCapOverride({ ...dedupeOff, allowOverCap: true })).toBe(true);
    expect(hasActiveStreamCapOverride(treePullOff)).toBe(false);
    expect(hasActiveStreamCapOverride({ ...treePullOff, streamCap: 24 })).toBe(true);
    expect(hasActiveStreamCapOverride(downloadOff)).toBe(false);
    expect(hasActiveStreamCapOverride({ ...downloadOff, streamCap: 32 })).toBe(true);
    expect(hasActiveStreamCapOverride({ ...uploadCustom, streamCap: 0 })).toBe(false);
    expect(hasActiveStreamCapOverride(uploadCustom)).toBe(true);
  });

  describe('computeTreePullPolicy', () => {
    it('computes single-account defaults and recommendedManual fallback', () => {
      const metrics = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'auto',
        concurrency: 0,
        streamCap: 0,
      });

      expect(metrics.recCap).toBe(16);
      expect(metrics.hardCap).toBe(36);
      expect(metrics.effCap).toBe(16);
      expect(metrics.hasCustomCap).toBe(false);
      expect(metrics.isManual).toBe(false);
      expect(metrics.isFinalized).toBe(false);
      expect(metrics.recommendedManual).toBe(8);
      expect(metrics.warningText).toBe('');
    });

    it('marks calibration finalized when calibratedAt is set or lockedVal reaches effCap', () => {
      const byTimestamp = computeTreePullPolicy({
        carrier: poolCarrier,
        concurrencyMode: 'auto',
        concurrency: 12,
        streamCap: 0,
        calibratedAt: '2026-01-01T12:00:00Z',
      });
      expect(byTimestamp.isFinalized).toBe(true);
      expect(byTimestamp.calAt).not.toBe('');

      const byCap = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'auto',
        concurrency: 16,
        streamCap: 0,
      });
      expect(byCap.isFinalized).toBe(true);
    });

    it('treats invalid calibratedAt timestamps as uncalibrated instead of Invalid Date', () => {
      const metrics = computeTreePullPolicy({
        carrier: poolCarrier,
        concurrencyMode: 'auto',
        concurrency: 12,
        streamCap: 0,
        calibratedAt: 'not-a-valid-timestamp',
      });

      expect(metrics.calAt).toBe('');
      expect(metrics.isFinalized).toBe(false);
    });

    it('scales pool recommendedManual, clamps custom caps to [1, hardCap], and handles manual <= 0', () => {
      const poolAuto = computeTreePullPolicy({
        carrier: { accountCount: 12, projectCount: 2, isPool: true, poolName: '大号池' },
        concurrencyMode: 'auto',
        concurrency: 0,
        streamCap: 0,
      });
      expect(poolAuto.recCap).toBe(96);
      expect(poolAuto.hardCap).toBe(512);
      expect(poolAuto.recommendedManual).toBe(24);

      const clampedCustomLow = computeTreePullPolicy({
        carrier: poolCarrier,
        concurrencyMode: 'auto',
        concurrency: 20,
        streamCap: 8,
      });
      expect(clampedCustomLow.effCap).toBe(8);
      expect(clampedCustomLow.isOverCap).toBe(false);
      expect(clampedCustomLow.recommendedManual).toBe(8);
      expect(clampedCustomLow.warningText).toBe('');

      const clampedToHardCap = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'auto',
        concurrency: 0,
        streamCap: 999,
      });
      expect(clampedToHardCap.effCap).toBe(36);
      expect(clampedToHardCap.isOverCap).toBe(true);
      expect(clampedToHardCap.warningText).toContain('高于推荐上限 16 流');

      const manualZero = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'manual',
        concurrency: 0,
        streamCap: 0,
      });
      expect(manualZero.manualVal).toBe(1);
      expect(manualZero.lockedVal).toBe(0);
      expect(manualZero.warningText).toBe('');
    });

    it('emits truncation warning when manual value exceeds effCap and over-cap warning above recCap', () => {
      const atBoundary = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'manual',
        concurrency: 16,
        streamCap: 0,
      });
      expect(atBoundary.warningText).toBe('');

      const truncated = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'manual',
        concurrency: 20,
        streamCap: 0,
      });
      expect(truncated.warningText).toContain('超过当前上限 16 流');

      const overRecCap = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'manual',
        concurrency: 20,
        streamCap: 24,
      });
      expect(overRecCap.effCap).toBe(24);
      expect(overRecCap.isOverCap).toBe(true);
      expect(overRecCap.warningText).toContain('高于推荐上限 16 流');

      const truncatedCustomLow = computeTreePullPolicy({
        carrier: singleCarrier,
        concurrencyMode: 'manual',
        concurrency: 10,
        streamCap: 8,
      });
      expect(truncatedCustomLow.warningText).toContain('超过当前上限 8 流');
    });
  });

  describe('computeMetaDownloadPolicy', () => {
    it('handles local mount mode with fixed cap 16, auto 4, and no cloud over-cap warning', () => {
      const metrics = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: true,
        streams: 0,
        streamCap: 40,
      });

      expect(metrics.effCap).toBe(16);
      expect(metrics.autoEff).toBe(4);
      expect(metrics.activeStreams).toBe(4);
      expect(metrics.showOverWarning).toBe(false);
      expect(metrics.warningText).toBe('');

      const manualOverLocalCap = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: true,
        streams: 24,
        streamCap: 0,
      });
      expect(manualOverLocalCap.isAuto).toBe(false);
      expect(manualOverLocalCap.activeStreams).toBe(16);
      expect(manualOverLocalCap.showOverWarning).toBe(false);
      expect(manualOverLocalCap.warningText).toBe('');
    });

    it('computes cloud download cap, clamps boundaries, and emits over-cap warnings', () => {
      const atRecBoundary = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: false,
        streams: 24,
        streamCap: 0,
      });
      expect(atRecBoundary.effCap).toBe(24);
      expect(atRecBoundary.activeStreams).toBe(24);
      expect(atRecBoundary.showOverWarning).toBe(false);
      expect(atRecBoundary.warningText).toBe('');

      const clampedLowCap = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: false,
        streams: -3,
        streamCap: 8,
      });
      expect(clampedLowCap.isAuto).toBe(true);
      expect(clampedLowCap.effCap).toBe(8);
      expect(clampedLowCap.autoEff).toBe(8);
      expect(clampedLowCap.showOverWarning).toBe(false);

      const autoOverRecCap = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: false,
        streams: 0,
        streamCap: 999,
      });
      expect(autoOverRecCap.effCap).toBe(48);
      expect(autoOverRecCap.showOverWarning).toBe(true);
      expect(autoOverRecCap.warningText).toContain('高于推荐上限 24 流');

      const metrics = computeMetaDownloadPolicy({
        carrier: singleCarrier,
        isLocalMount: false,
        streams: 30,
        streamCap: 32,
      });

      expect(metrics.recCap).toBe(24);
      expect(metrics.hardCap).toBe(48);
      expect(metrics.effCap).toBe(32);
      expect(metrics.activeStreams).toBe(30);
      expect(metrics.showOverWarning).toBe(true);
      expect(metrics.warningText).toContain('高于推荐上限 24 流');
    });
  });

  describe('computeMetaUploadPolicy', () => {
    it('clamps writableCount to at least 1, enforces hard/custom caps, and warns above recommended cap', () => {
      const autoMetrics = computeMetaUploadPolicy({
        writableCount: 0,
        streams: 0,
        streamCap: 0,
      });
      expect(autoMetrics.effN).toBe(1);
      expect(autoMetrics.recCap).toBe(6);
      expect(autoMetrics.autoEff).toBe(4);
      expect(autoMetrics.warningText).toBe('');

      const negativeWritable = computeMetaUploadPolicy({
        writableCount: -4,
        streams: 6,
        streamCap: 0,
      });
      expect(negativeWritable.effN).toBe(1);
      expect(negativeWritable.activeStreams).toBe(6);
      expect(negativeWritable.showOverWarning).toBe(false);

      const clampedLow = computeMetaUploadPolicy({
        writableCount: 3,
        streams: 0,
        streamCap: 2,
      });
      expect(clampedLow.effCap).toBe(2);
      expect(clampedLow.autoEff).toBe(2);
      expect(clampedLow.showOverWarning).toBe(false);

      const clampedHard = computeMetaUploadPolicy({
        writableCount: 1,
        streams: 0,
        streamCap: 99,
      });
      expect(clampedHard.effCap).toBe(8);
      expect(clampedHard.showOverWarning).toBe(true);
      expect(clampedHard.warningText).toContain('高于推荐上限 6 流');

      const manualOverDefaultCap = computeMetaUploadPolicy({
        writableCount: 1,
        streams: 10,
        streamCap: 0,
      });
      expect(manualOverDefaultCap.activeStreams).toBe(6);
      expect(manualOverDefaultCap.showOverWarning).toBe(true);

      const overMetrics = computeMetaUploadPolicy({
        writableCount: 2,
        streams: 10,
        streamCap: 12,
      });
      expect(overMetrics.recCap).toBe(8);
      expect(overMetrics.hardCap).toBe(16);
      expect(overMetrics.effCap).toBe(12);
      expect(overMetrics.showOverWarning).toBe(true);
      expect(overMetrics.warningText).toContain('高于推荐上限 8 流');
    });
  });

  describe('computeDedupeWritePolicy', () => {
    it('handles auto mode, writableCount clamping, exact boundaries, and multi-account scaling', () => {
      const zeroWritableAuto = computeDedupeWritePolicy({
        writableCount: 0,
        concurrency: 0,
        allowOverCap: false,
      });
      expect(zeroWritableAuto.effN).toBe(1);
      expect(zeroWritableAuto.recWriteCap).toBe(6);
      expect(zeroWritableAuto.hardWriteCap).toBe(8);
      expect(zeroWritableAuto.autoWrite).toBe(4);
      expect(zeroWritableAuto.isAuto).toBe(true);
      expect(zeroWritableAuto.activeWrite).toBe(4);
      expect(zeroWritableAuto.warningText).toBe('');

      const autoWithAllowOverCap = computeDedupeWritePolicy({
        writableCount: 5,
        concurrency: -2,
        allowOverCap: true,
      });
      expect(autoWithAllowOverCap.isAuto).toBe(true);
      expect(autoWithAllowOverCap.recWriteCap).toBe(12);
      expect(autoWithAllowOverCap.hardWriteCap).toBe(16);
      expect(autoWithAllowOverCap.effWriteCap).toBe(16);
      expect(autoWithAllowOverCap.autoWrite).toBe(8);
      expect(autoWithAllowOverCap.warningText).toContain('高于推荐上限 12 流');

      const atRecCapBoundary = computeDedupeWritePolicy({
        writableCount: 1,
        concurrency: 6,
        allowOverCap: false,
      });
      expect(atRecCapBoundary.activeWrite).toBe(6);
      expect(atRecCapBoundary.warningText).toBe('');

      const atHardCapBoundary = computeDedupeWritePolicy({
        writableCount: 1,
        concurrency: 8,
        allowOverCap: true,
      });
      expect(atHardCapBoundary.activeWrite).toBe(8);
      expect(atHardCapBoundary.warningText).toContain('高于推荐上限 6 流');
    });

    it('emits distinct warnings for truncation without allowOverCap, hard-cap truncation, and over-recCap', () => {
      const blockedByRecCap = computeDedupeWritePolicy({
        writableCount: 1,
        concurrency: 7,
        allowOverCap: false,
      });
      expect(blockedByRecCap.effWriteCap).toBe(6);
      expect(blockedByRecCap.activeWrite).toBe(6);
      expect(blockedByRecCap.warningText).toContain('超过当前上限 6 流');
      expect(blockedByRecCap.warningText).toContain('允许超过推荐上限');

      const overHardCap = computeDedupeWritePolicy({
        writableCount: 1,
        concurrency: 12,
        allowOverCap: true,
      });
      expect(overHardCap.effWriteCap).toBe(8);
      expect(overHardCap.activeWrite).toBe(8);
      expect(overHardCap.warningText).toContain('超过硬上限 8 流');

      const allowedOverRecCap = computeDedupeWritePolicy({
        writableCount: 1,
        concurrency: 7,
        allowOverCap: true,
      });
      expect(allowedOverRecCap.activeWrite).toBe(7);
      expect(allowedOverRecCap.warningText).toContain('高于推荐上限 6 流');
    });
  });

  it('sanitizes non-finite, negative, and fractional inputs across policy helpers', () => {
    expect(parsePositiveStreamInput('Infinity')).toBe(1);
    expect(parsePositiveStreamInput('-Infinity')).toBe(1);
    expect(parsePositiveStreamInput('12.9')).toBe(12);
    expect(clampCustomStreamCap('Infinity', 36)).toBe(1);
    expect(clampCustomStreamCap('20', Number.NaN)).toBe(1);
    expect(clampCustomStreamCap('12.7', 36)).toBe(12);

    const treeMetrics = computeTreePullPolicy({
      carrier: singleCarrier,
      concurrencyMode: 'manual',
      concurrency: Number.NaN,
      streamCap: Number.POSITIVE_INFINITY,
    });
    expect(treeMetrics.manualVal).toBe(1);
    expect(treeMetrics.hasCustomCap).toBe(false);
    expect(treeMetrics.effCap).toBe(16);

    const dlMetrics = computeMetaDownloadPolicy({
      carrier: singleCarrier,
      isLocalMount: false,
      streams: Number.POSITIVE_INFINITY,
      streamCap: Number.NaN,
    });
    expect(dlMetrics.isAuto).toBe(true);
    expect(dlMetrics.hasCustomCap).toBe(false);

    const ulMetrics = computeMetaUploadPolicy({
      writableCount: Number.NaN,
      streams: 3.9,
      streamCap: Number.POSITIVE_INFINITY,
    });
    expect(ulMetrics.effN).toBe(1);
    expect(ulMetrics.activeStreams).toBe(3);
    expect(ulMetrics.hasCustomCap).toBe(false);

    const dedupeMetrics = computeDedupeWritePolicy({
      writableCount: Number.POSITIVE_INFINITY,
      concurrency: Number.NaN,
      allowOverCap: false,
    });
    expect(dedupeMetrics.effN).toBe(1);
    expect(dedupeMetrics.isAuto).toBe(true);
  });
});
