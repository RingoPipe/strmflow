import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import {
  isOpenListDrive,
  parseOpenListConfig,
  type CloudProviderType,
  type DriveRecord,
} from '../../../types/drives';
import {
  recommendedTreeStreamCap,
  resolveCarrierSummary,
  type CarrierLookupIndex,
} from '../../../utils/streamCalibration';
import type {
  DriveCarrierBadge,
  DriveCarrierMeta,
  DriveJobProgress,
  DriveRowViewModel,
  PendingDriveJob,
} from './driveListTypes';

export function getDriveTypeLabel(isTeamDrive: boolean, providerType?: CloudProviderType): string {
  if (providerType === 'open_list') {
    return 'OpenList';
  }
  return isTeamDrive ? '共享盘' : '个人盘';
}

export function getWatchStatusLabel(hasWatch: boolean): string {
  return hasWatch ? 'Push监听' : '轮询/手动';
}

export function formatCursorToken(startPageToken: string): string {
  return `#${startPageToken || '-'}`;
}

export function computeDriveJobProgress(activeJob?: ActiveJob): DriveJobProgress {
  const total = activeJob?.total;
  const hasTotal = typeof total === 'number' && Number.isFinite(total) && total > 0;
  if (!activeJob || !hasTotal) {
    return { hasTotal, percent: null };
  }
  const phase = typeof activeJob.phase === 'string' ? activeJob.phase : '';
  const processed =
    typeof activeJob.processed === 'number' && Number.isFinite(activeJob.processed)
      ? activeJob.processed
      : 0;
  const percent = phase.includes('写入 SQLite')
    ? 99
    : Math.max(0, Math.min(98, Math.round((processed / total) * 100)));
  return { hasTotal, percent };
}

export function formatPullConcurrencyLabel(drive: DriveRecord, effectiveCap: number): string {
  const isManual = drive.pull_concurrency_mode === 'manual';
  const conc = drive.pull_concurrency || 0;
  const isPendingContinue =
    !isManual && conc > 0 && !drive.pull_calibrated_at && conc < effectiveCap;

  if (isManual) {
    return `手动 ${Math.max(1, conc)} 流`;
  }
  if (isPendingContinue) {
    return `已测 ${conc} 流（可续探）`;
  }
  if (conc > 0) {
    return `锁定 ${conc} 流`;
  }
  return `自动探顶 (上限 ${effectiveCap} 流)`;
}

export function resolveDriveCarrierMeta(
  drive: DriveRecord,
  accounts: GoogleAccount[],
  pools: AccountPool[],
  carrierIndex?: CarrierLookupIndex
): DriveCarrierMeta {
  if (isOpenListDrive(drive)) {
    const cfg = parseOpenListConfig(drive.provider_config_json);
    const hostLabel = cfg.host || 'OpenList 未配置地址';
    const rootLabel = cfg.root_path || '/';
    return {
      accountName: hostLabel,
      watchAccountName: null,
      carrierBadge: {
        kind: 'single',
        label: `根目录 ${rootLabel} · ${cfg.qps_limit} QPS`,
        title: `OpenList 来源：${hostLabel}（根目录 ${rootLabel} · 限速 ${cfg.qps_limit} QPS）`,
      },
      concurrencyLabel: `${cfg.qps_limit} QPS`,
      effectiveCap: 1,
      recommendedCap: 1,
    };
  }
  const account = carrierIndex
    ? carrierIndex.accountsById.get(drive.account_id)
    : accounts.find((a) => a.id === drive.account_id);
  const watchAccount =
    drive.watch_account_id && drive.watch_account_id !== drive.account_id
      ? carrierIndex
        ? carrierIndex.accountsById.get(drive.watch_account_id)
        : accounts.find((a) => a.id === drive.watch_account_id)
      : undefined;
  const boundPool = drive.pool_id
    ? carrierIndex
      ? carrierIndex.poolsById.get(drive.pool_id)
      : pools.find((p) => p.id === drive.pool_id)
    : undefined;
  const carrier = resolveCarrierSummary(
    drive.pool_id,
    drive.account_id,
    pools,
    accounts,
    carrierIndex
  );
  const recommendedCap = recommendedTreeStreamCap(carrier.accountCount, carrier.projectCount);
  const effectiveCap =
    drive.pull_stream_cap && drive.pull_stream_cap > 0 ? drive.pull_stream_cap : recommendedCap;
  const concurrencyLabel = formatPullConcurrencyLabel(drive, effectiveCap);

  let carrierBadge: DriveCarrierBadge = null;
  if (boundPool) {
    carrierBadge = {
      kind: 'pool',
      label: `载体：${boundPool.name}（${carrier.accountCount}号）· ${concurrencyLabel}`,
      title: `读流载体：${boundPool.name}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目 · 推荐上限 ${recommendedCap} 流）`,
    };
  } else if (drive.is_team_drive && drive.drive_id !== 'root') {
    carrierBadge = {
      kind: 'single',
      label: `单号载体 · ${concurrencyLabel}`,
      title: `读流载体：单账号（推荐上限 ${recommendedCap} 流）`,
    };
  }

  return {
    accountName: account?.name || drive.account_id,
    watchAccountName: watchAccount?.name ?? null,
    carrierBadge,
    concurrencyLabel,
    effectiveCap,
    recommendedCap,
  };
}

export function buildDriveRowViewModel(
  drive: DriveRecord,
  accounts: GoogleAccount[],
  pools: AccountPool[],
  driveJobById: Map<string, ActiveJob>,
  pendingJobs: Record<string, PendingDriveJob>,
  precomputedCarrierMeta?: DriveCarrierMeta
): DriveRowViewModel {
  const activeJob = driveJobById.get(drive.drive_id);
  const pendingJob = pendingJobs[drive.drive_id];
  const isBusy = Boolean(activeJob || pendingJob);

  return {
    drive,
    hasWatch: Boolean(drive.watch_channel_id),
    activeJob,
    pendingJob,
    isBusy,
    busyLabel: activeJob?.action_label || pendingJob?.label || '',
    progress: computeDriveJobProgress(activeJob),
    carrierMeta: precomputedCarrierMeta ?? resolveDriveCarrierMeta(drive, accounts, pools),
  };
}
