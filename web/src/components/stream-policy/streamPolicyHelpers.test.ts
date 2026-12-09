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
    expect(parsePositiveStreamInput('0')).toBe(1);
    expect(parsePositiveStreamInput('-5')).toBe(1);
    expect(parsePositiveStreamInput('abc')).toBe(1);

    expect(clampCustomStreamCap('20', 36)).toBe(20);
    expect(clampCustomStreamCap('999', 36)).toBe(36);
    expect(clampCustomStreamCap('0', 36)).toBe(1);
    expect(clampCustomStreamCap('not-a-num', 36)).toBe(1);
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

    it('emits truncation warning when manual value exceeds effCap and over-cap warning above recCap', () => {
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
    });

    it('computes cloud download cap and over-cap warning', () => {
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
    it('clamps writableCount to at least 1 and warns above recommended cap', () => {
      const autoMetrics = computeMetaUploadPolicy({
        writableCount: 0,
        streams: 0,
        streamCap: 0,
      });
      expect(autoMetrics.effN).toBe(1);
      expect(autoMetrics.recCap).toBe(6);
      expect(autoMetrics.autoEff).toBe(4);
      expect(autoMetrics.warningText).toBe('');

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
});
