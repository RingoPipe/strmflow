import type React from 'react';
import type { CarrierSummary } from '../../utils/streamCalibration';

export interface BaseStreamPolicyProps {
  label: string;
  tip?: string;
}

export interface TreePullStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'tree_pull';
  carrier: CarrierSummary;
  concurrencyMode: 'auto' | 'manual';
  concurrency: number;
  streamCap: number;
  calibratedAt?: string | null;
  totalNodesLabel?: string;
  busy?: boolean;
  onModeChange: (nextMode: 'auto' | 'manual', recommendedManual: number) => void;
  onConcurrencyChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
  onResetLock: () => void;
  onContinueCalibrate: () => void;
  onRecalibrate: () => void;
}

export interface MetaDownloadStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'meta_stream';
  direction: 'download';
  carrier: CarrierSummary;
  isLocalMount: boolean;
  streams: number;
  streamCap: number;
  onStreamsChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
}

export interface MetaUploadStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'meta_stream';
  direction: 'upload';
  writableCount: number;
  streams: number;
  streamCap: number;
  onStreamsChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
}

export interface DedupeWriteStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'dedupe_write';
  writableCount: number;
  concurrency: number;
  allowOverCap: boolean;
  writeSourceDesc: string;
  writeBlocked: boolean;
  poolSelector?: React.ReactNode;
  onConcurrencyChange: (next: number) => void;
  onAllowOverCapChange: (next: boolean) => void;
}

export type StreamPolicyFieldProps =
  | TreePullStreamPolicyProps
  | MetaDownloadStreamPolicyProps
  | MetaUploadStreamPolicyProps
  | DedupeWriteStreamPolicyProps;

export interface TreePullPolicyMetrics {
  recCap: number;
  hardCap: number;
  hasCustomCap: boolean;
  effCap: number;
  isOverCap: boolean;
  isManual: boolean;
  lockedVal: number;
  manualVal: number;
  calAt: string;
  isFinalized: boolean;
  recommendedManual: number;
  warningText: string;
}

export interface MetaDownloadPolicyMetrics {
  recCap: number;
  hardCap: number;
  hasCustomCap: boolean;
  effCap: number;
  isAuto: boolean;
  autoEff: number;
  activeStreams: number;
  showOverWarning: boolean;
  warningText: string;
}

export interface MetaUploadPolicyMetrics {
  effN: number;
  recCap: number;
  hardCap: number;
  hasCustomCap: boolean;
  effCap: number;
  isAuto: boolean;
  autoEff: number;
  activeStreams: number;
  showOverWarning: boolean;
  warningText: string;
}

export interface DedupeWritePolicyMetrics {
  effN: number;
  recWriteCap: number;
  hardWriteCap: number;
  autoWrite: number;
  effWriteCap: number;
  isAuto: boolean;
  activeWrite: number;
  warningText: string;
}
