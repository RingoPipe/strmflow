import type { CarrierSummary } from '../../../utils/streamCalibration';
import type { StreamPolicyFieldProps } from '../streamPolicyTypes';

export function formatCarrierCaption(carrier: CarrierSummary): string {
  return carrier.isPool
    ? `${carrier.poolName}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目）`
    : '单账号（1 号 · 1 项目）';
}

export function hasActiveStreamCapOverride(props: StreamPolicyFieldProps): boolean {
  return props.mode === 'dedupe_write' ? props.allowOverCap : props.streamCap > 0;
}

export function parsePositiveStreamInput(rawValue: string): number {
  const n = Number(rawValue);
  if (!Number.isFinite(n) || n < 1) return 1;
  return Math.floor(n);
}

export function clampCustomStreamCap(rawValue: string, hardCap: number): number {
  const safeHardCap = Number.isFinite(hardCap) ? Math.max(1, Math.floor(hardCap)) : 1;
  const n = Number(rawValue);
  if (!Number.isFinite(n) || n < 1) return 1;
  return Math.min(safeHardCap, Math.floor(n));
}
