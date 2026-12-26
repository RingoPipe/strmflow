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
  const recCap = recommendedTreeStreamCap(carrier.accountCount, carrier.projectCount);
  const hardCap = hardTreeStreamCap(carrier.accountCount);
  const hasCustomCap = streamCap > 0;
  const effCap = hasCustomCap ? Math.max(1, Math.min(streamCap, hardCap)) : recCap;
  const isOverCap = effCap > recCap;
  const isManual = concurrencyMode === 'manual';
  const lockedVal = concurrency || 0;
  const manualVal = Math.max(1, concurrency || 1);
  const parsedCalibratedAt = calibratedAt ? new Date(calibratedAt) : null;
  const calAt =
    parsedCalibratedAt && !Number.isNaN(parsedCalibratedAt.getTime())
      ? parsedCalibratedAt.toLocaleString()
      : '';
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
