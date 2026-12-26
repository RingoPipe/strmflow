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
  const safeAccountCount = Number.isFinite(carrier.accountCount)
    ? Math.max(1, Math.floor(carrier.accountCount))
    : 1;
  const safeProjectCount = Number.isFinite(carrier.projectCount)
    ? Math.max(1, Math.floor(carrier.projectCount))
    : 1;
  const safeStreams = Number.isFinite(streams) && streams > 0 ? Math.floor(streams) : 0;
  const safeStreamCap = Number.isFinite(streamCap) && streamCap > 0 ? Math.floor(streamCap) : 0;
  const recCap = recommendedMetaDownloadStreamCap(safeAccountCount, safeProjectCount);
  const hardCap = hardMetaDownloadStreamCap(safeAccountCount);
  const hasCustomCap = safeStreamCap > 0;
  const effCap = isLocalMount
    ? 16
    : hasCustomCap
      ? Math.max(1, Math.min(safeStreamCap, hardCap))
      : recCap;
  const isAuto = safeStreams <= 0;
  const autoEff = autoMetaDownloadStreams(
    safeAccountCount,
    safeProjectCount,
    isLocalMount,
    safeStreamCap
  );
  const activeStreams = isAuto ? autoEff : Math.min(safeStreams, effCap);
  const showOverWarning = !isLocalMount && (effCap > recCap || (!isAuto && safeStreams > recCap));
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
  const effN = Number.isFinite(writableCount) ? Math.max(1, Math.floor(writableCount)) : 1;
  const safeStreams = Number.isFinite(streams) && streams > 0 ? Math.floor(streams) : 0;
  const safeStreamCap = Number.isFinite(streamCap) && streamCap > 0 ? Math.floor(streamCap) : 0;
  const recCap = recommendedCloudWriteStreamCap(effN);
  const hardCap = hardCloudWriteStreamCap(effN);
  const hasCustomCap = safeStreamCap > 0;
  const effCap = hasCustomCap ? Math.max(1, Math.min(safeStreamCap, hardCap)) : recCap;
  const isAuto = safeStreams <= 0;
  const autoEff = autoCloudWriteStreams(effN, safeStreamCap);
  const activeStreams = isAuto ? autoEff : Math.min(safeStreams, effCap);
  const showOverWarning = effCap > recCap || (!isAuto && safeStreams > recCap);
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
