import { hardTreeStreamCap, recommendedTreeStreamCap } from '../../../utils/streamCalibration';
import type { TreePullPolicyMetrics, TreePullStreamPolicyProps } from '../streamPolicyTypes';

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
  const safeAccountCount = Number.isFinite(carrier.accountCount)
    ? Math.max(1, Math.floor(carrier.accountCount))
    : 1;
  const safeProjectCount = Number.isFinite(carrier.projectCount)
    ? Math.max(1, Math.floor(carrier.projectCount))
    : 1;
  const safeConcurrency =
    Number.isFinite(concurrency) && concurrency > 0 ? Math.floor(concurrency) : 0;
  const safeStreamCap = Number.isFinite(streamCap) && streamCap > 0 ? Math.floor(streamCap) : 0;
  const recCap = recommendedTreeStreamCap(safeAccountCount, safeProjectCount);
  const hardCap = hardTreeStreamCap(safeAccountCount);
  const hasCustomCap = safeStreamCap > 0;
  const effCap = hasCustomCap ? Math.max(1, Math.min(safeStreamCap, hardCap)) : recCap;
  const isOverCap = effCap > recCap;
  const isManual = concurrencyMode === 'manual';
  const lockedVal = safeConcurrency;
  const manualVal = Math.max(1, safeConcurrency || 1);
  const parsedCalibratedAt = calibratedAt ? new Date(calibratedAt) : null;
  const calAt =
    parsedCalibratedAt && !Number.isNaN(parsedCalibratedAt.getTime())
      ? parsedCalibratedAt.toLocaleString()
      : '';
  const isFinalized = Boolean(calAt) || lockedVal >= effCap;
  const recommendedManual =
    safeConcurrency > 0
      ? Math.min(safeConcurrency, effCap)
      : Math.min(effCap, safeAccountCount <= 1 ? 8 : Math.max(16, safeAccountCount * 2));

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
