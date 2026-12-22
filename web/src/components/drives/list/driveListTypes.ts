import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';

export interface PendingDriveJob {
  label: string;
  startedAt: number;
}

export interface DriveJobProgress {
  hasTotal: boolean;
  percent: number | null;
}

export type DriveCarrierBadge =
  | {
      kind: 'pool';
      label: string;
      title: string;
    }
  | {
      kind: 'single';
      label: string;
      title: string;
    }
  | null;

export interface DriveCarrierMeta {
  accountName: string;
  watchAccountName: string | null;
  carrierBadge: DriveCarrierBadge;
  concurrencyLabel: string;
  effectiveCap: number;
  recommendedCap: number;
}

export interface DriveRowViewModel {
  drive: DriveRecord;
  hasWatch: boolean;
  activeJob?: ActiveJob;
  pendingJob?: PendingDriveJob;
  isBusy: boolean;
  busyLabel: string;
  progress: DriveJobProgress;
  carrierMeta: DriveCarrierMeta;
}

export interface DriveRowActionHandlers {
  onBrowse: (drive: DriveRecord) => void;
  onIncrementalSync: (drive: DriveRecord) => Promise<void>;
  onFullTreePull: (drive: DriveRecord) => Promise<void>;
  onToggleWatch: (drive: DriveRecord, hasWatch: boolean) => Promise<void>;
  onLoadDuplicates: (driveId: string) => void;
  onEditDrive: (drive: DriveRecord) => void;
  onDeleteDrive: (drive: DriveRecord) => Promise<void>;
  onControlJob: (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => Promise<void>;
}
