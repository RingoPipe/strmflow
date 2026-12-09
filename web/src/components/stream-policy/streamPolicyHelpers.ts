import {
  autoCloudWriteStreams,
  autoMetaDownloadStreams,
  hardCloudWriteStreamCap,
  hardMetaDownloadStreamCap,
  hardTreeStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedMetaDownloadStreamCap,
  recommendedTreeStreamCap,
  type CarrierSummary,
} from '../../utils/streamCalibration';
import type {
  DedupeWritePolicyMetrics,
  DedupeWriteStreamPolicyProps,
  MetaDownloadPolicyMetrics,
  MetaDownloadStreamPolicyProps,
  MetaUploadPolicyMetrics,
  MetaUploadStreamPolicyProps,
  StreamPolicyFieldProps,
  TreePullPolicyMetrics,
  TreePullStreamPolicyProps,
} from './streamPolicyTypes';

export function formatCarrierCaption(carrier: CarrierSummary): string {
  return carrier.isPool
    ? `${carrier.poolName}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目）`
    : '单账号（1 号 · 1 项目）';
}

export function hasActiveStreamCapOverride(props: StreamPolicyFieldProps): boolean {
  return props.mode === 'dedupe_write' ? props.allowOverCap : props.streamCap > 0;
}

export function parsePositiveStreamInput(rawValue: string): number {
  return Math.max(1, Number(rawValue) || 1);
}

export function clampCustomStreamCap(rawValue: string, hardCap: number): number {
  return Math.max(1, Math.min(hardCap, Number(rawValue) || 1));
}

export function computeTreePullPolicy({
  carrier,
  concurrencyMode,
  concurrency,
  streamCap,
  calibratedAt,
}: Pick<
  TreePullStreamPolicyProps,
  'carrier' | 'concurrencyMode' | 'concurrency' | 'streamCap' | 'calibratedAt'
>): TreePullPolicyMetrics {
  const recCap = recommendedTreeStreamCap(carrier.accountCount, carrier.projectCount);
  const hardCap = hardTreeStreamCap(carrier.accountCount);
  const hasCustomCap = streamCap > 0;
  const effCap = hasCustomCap ? Math.max(1, Math.min(streamCap, hardCap)) : recCap;
  const isOverCap = effCap > recCap;
  const isManual = concurrencyMode === 'manual';
  const lockedVal = concurrency || 0;
  const manualVal = Math.max(1, concurrency || 1);
  const calAt = calibratedAt ? new Date(calibratedAt).toLocaleString() : '';
  const isFinalized = Boolean(calAt) || lockedVal >= effCap;
  const recommendedManual =
    concurrency > 0
      ? Math.min(concurrency, effCap)
      : Math.min(effCap, carrier.accountCount <= 1 ? 8 : Math.max(16, carrier.accountCount * 2));

  let warningText = '';
  if (isManual && manualVal > effCap) {
    warningText = `超过当前上限 ${effCap} 流，运行时将截断至 ${effCap} 流`;
  } else if (isOverCap || (isManual && manualVal > recCap)) {
    warningText = `高于推荐上限 ${recCap} 流，可能触发单号或单项目 QPS 退避`;
  }

  return {
    recCap,
    hardCap,
    hasCustomCap,
    effCap,
    isOverCap,
    isManual,
    lockedVal,
    manualVal,
    calAt,
    isFinalized,
    recommendedManual,
    warningText,
  };
}

export function computeMetaDownloadPolicy({
  carrier,
  isLocalMount,
  streams,
  streamCap,
}: Pick<
  MetaDownloadStreamPolicyProps,
  'carrier' | 'isLocalMount' | 'streams' | 'streamCap'
>): MetaDownloadPolicyMetrics {
  const recCap = recommendedMetaDownloadStreamCap(carrier.accountCount, carrier.projectCount);
  const hardCap = hardMetaDownloadStreamCap(carrier.accountCount);
  const hasCustomCap = streamCap > 0;
  const effCap = isLocalMount
    ? 16
    : hasCustomCap
      ? Math.max(1, Math.min(streamCap, hardCap))
      : recCap;
  const isAuto = !streams || streams <= 0;
  const autoEff = autoMetaDownloadStreams(
    carrier.accountCount,
    carrier.projectCount,
    isLocalMount,
    streamCap
  );
  const activeStreams = isAuto ? autoEff : Math.min(streams, effCap);
  const showOverWarning = !isLocalMount && (effCap > recCap || (!isAuto && streams > recCap));
  const warningText = showOverWarning
    ? `高于推荐上限 ${recCap} 流可能受本地 IOPS 或单项目 QPS 限制`
    : '';

  return {
    recCap,
    hardCap,
    hasCustomCap,
    effCap,
    isAuto,
    autoEff,
    activeStreams,
    showOverWarning,
    warningText,
  };
}

export function computeMetaUploadPolicy({
  writableCount,
  streams,
  streamCap,
}: Pick<
  MetaUploadStreamPolicyProps,
  'writableCount' | 'streams' | 'streamCap'
>): MetaUploadPolicyMetrics {
  const effN = Math.max(1, writableCount);
  const recCap = recommendedCloudWriteStreamCap(effN);
  const hardCap = hardCloudWriteStreamCap(effN);
  const hasCustomCap = streamCap > 0;
  const effCap = hasCustomCap ? Math.max(1, Math.min(streamCap, hardCap)) : recCap;
  const isAuto = !streams || streams <= 0;
  const autoEff = autoCloudWriteStreams(effN, streamCap);
  const activeStreams = isAuto ? autoEff : Math.min(streams, effCap);
  const showOverWarning = effCap > recCap || (!isAuto && streams > recCap);
  const warningText = showOverWarning
    ? `高于推荐上限 ${recCap} 流易逼近共享盘写锁上限（约 7.5 次/s）`
    : '';

  return {
    effN,
    recCap,
    hardCap,
    hasCustomCap,
    effCap,
    isAuto,
    autoEff,
    activeStreams,
    showOverWarning,
    warningText,
  };
}

export function computeDedupeWritePolicy({
  writableCount,
  concurrency,
  allowOverCap,
}: Pick<
  DedupeWriteStreamPolicyProps,
  'writableCount' | 'concurrency' | 'allowOverCap'
>): DedupeWritePolicyMetrics {
  const effN = Math.max(1, writableCount);
  const recWriteCap = recommendedCloudWriteStreamCap(effN);
  const hardWriteCap = hardCloudWriteStreamCap(effN);
  const autoWrite = autoCloudWriteStreams(effN);
  const effWriteCap = allowOverCap ? hardWriteCap : recWriteCap;
  const isAuto = !concurrency || concurrency <= 0;
  const activeWrite = isAuto ? autoWrite : Math.min(concurrency, effWriteCap);

  let warningText = '';
  if (!isAuto && concurrency > recWriteCap && !allowOverCap) {
    warningText = `超过当前上限 ${recWriteCap} 流，运行时将截断至 ${recWriteCap} 流；如需超配请展开「高级上限」启用「允许超过推荐上限」`;
  } else if (!isAuto && concurrency > hardWriteCap) {
    warningText = `超过硬上限 ${hardWriteCap} 流，运行时将截断至 ${hardWriteCap} 流`;
  } else if (allowOverCap || (!isAuto && concurrency > recWriteCap)) {
    warningText = `高于推荐上限 ${recWriteCap} 流易触发共享盘写锁冲突或退避`;
  }

  return {
    effN,
    recWriteCap,
    hardWriteCap,
    autoWrite,
    effWriteCap,
    isAuto,
    activeWrite,
    warningText,
  };
}
