import {
  autoCloudWriteStreams,
  autoMetaDownloadStreams,
  hardCloudWriteStreamCap,
  hardMetaDownloadStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedMetaDownloadStreamCap,
} from '../../../utils/streamCalibration';
import type {
  MetaDownloadPolicyMetrics,
  MetaDownloadStreamPolicyProps,
  MetaUploadPolicyMetrics,
  MetaUploadStreamPolicyProps,
} from '../streamPolicyTypes';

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
