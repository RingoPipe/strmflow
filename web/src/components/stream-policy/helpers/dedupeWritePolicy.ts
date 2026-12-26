import {
  autoCloudWriteStreams,
  hardCloudWriteStreamCap,
  recommendedCloudWriteStreamCap,
} from '../../../utils/streamCalibration';
import type { DedupeWritePolicyMetrics, DedupeWriteStreamPolicyProps } from '../streamPolicyTypes';

export function computeDedupeWritePolicy({
  writableCount,
  concurrency,
  allowOverCap,
}: Pick<
  DedupeWriteStreamPolicyProps,
  'writableCount' | 'concurrency' | 'allowOverCap'
>): DedupeWritePolicyMetrics {
  const effN = Number.isFinite(writableCount) ? Math.max(1, Math.floor(writableCount)) : 1;
  const safeConcurrency =
    Number.isFinite(concurrency) && concurrency > 0 ? Math.floor(concurrency) : 0;
  const recWriteCap = recommendedCloudWriteStreamCap(effN);
  const hardWriteCap = hardCloudWriteStreamCap(effN);
  const autoWrite = autoCloudWriteStreams(effN);
  const effWriteCap = allowOverCap ? hardWriteCap : recWriteCap;
  const isAuto = safeConcurrency <= 0;
  const activeWrite = isAuto ? autoWrite : Math.min(safeConcurrency, effWriteCap);

  let warningText = '';
  if (!isAuto && safeConcurrency > recWriteCap && !allowOverCap) {
    warningText = `超过当前上限 ${recWriteCap} 流，运行时将截断至 ${recWriteCap} 流；如需超配请展开「高级上限」启用「允许超过推荐上限」`;
  } else if (!isAuto && safeConcurrency > hardWriteCap) {
    warningText = `超过硬上限 ${hardWriteCap} 流，运行时将截断至 ${hardWriteCap} 流`;
  } else if (allowOverCap) {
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
