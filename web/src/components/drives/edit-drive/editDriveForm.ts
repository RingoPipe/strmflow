import type { GoogleAccount } from '../../../types/accounts';
import { areOpenListConfigsEqual, parseOpenListConfig } from '../../../types/drives';
import {
  sanitizeOpenListConfig,
  toSafeNonNegativeInt,
  validateOpenListHost,
} from '../driveHelpers';
import type { DriveTreeController } from '../useDriveTree';

export type EditDriveDraft = NonNullable<DriveTreeController['editDrive']>;
export type EditDriveFieldErrors = Partial<
  Record<'account_id' | 'drive_name' | 'openlist_host', string>
>;

export interface UpdateDrivePayloadOverrides {
  pull_concurrency_mode?: 'auto' | 'manual';
  pull_concurrency?: number;
}

export function isEditDriveDirty(liveEditDrive: EditDriveDraft | null): boolean {
  if (!liveEditDrive) return false;
  if (liveEditDrive.provider_type === 'open_list') {
    const origCfg = parseOpenListConfig(liveEditDrive.original.provider_config_json);
    return (
      liveEditDrive.drive_name !== liveEditDrive.original.drive_name ||
      liveEditDrive.remark !== liveEditDrive.original.remark ||
      !areOpenListConfigsEqual(origCfg, liveEditDrive.openlist_config)
    );
  }
  return Boolean(
    liveEditDrive.account_id !== liveEditDrive.original.account_id ||
    liveEditDrive.watch_account_id !== (liveEditDrive.original.watch_account_id || '') ||
    liveEditDrive.pool_id !== (liveEditDrive.original.pool_id || '') ||
    liveEditDrive.pull_concurrency_mode !==
      (liveEditDrive.original.pull_concurrency_mode === 'manual' ? 'manual' : 'auto') ||
    liveEditDrive.pull_concurrency !== (liveEditDrive.original.pull_concurrency || 0) ||
    liveEditDrive.pull_stream_cap !== (liveEditDrive.original.pull_stream_cap || 0) ||
    liveEditDrive.drive_name !== liveEditDrive.original.drive_name ||
    liveEditDrive.remark !== liveEditDrive.original.remark
  );
}

export function reconcileEditDriveFieldErrors(
  current: EditDriveFieldErrors,
  prev: EditDriveDraft,
  next: EditDriveDraft
): EditDriveFieldErrors {
  const updated: EditDriveFieldErrors = { ...current };
  let changed = false;
  if (next.drive_name !== prev.drive_name) {
    if (!next.drive_name.trim()) {
      updated.drive_name = '请填写网盘名称';
      changed = true;
    } else if (updated.drive_name) {
      delete updated.drive_name;
      changed = true;
    }
  }
  if (next.provider_type === 'open_list') {
    if (next.openlist_config.host !== prev.openlist_config.host) {
      const hostErr = validateOpenListHost(next.openlist_config.host);
      if (hostErr) {
        updated.openlist_host = hostErr;
        changed = true;
      } else if (updated.openlist_host) {
        delete updated.openlist_host;
        changed = true;
      }
    }
    return changed ? updated : current;
  }
  if (next.account_id !== prev.account_id) {
    if (!next.account_id) {
      updated.account_id = '请选择所属授权账号';
      changed = true;
    } else if (updated.account_id) {
      delete updated.account_id;
      changed = true;
    }
  }
  return changed ? updated : current;
}

export function validateEditDriveDraft(draft: EditDriveDraft): EditDriveFieldErrors {
  const errors: EditDriveFieldErrors = {};
  if (draft.provider_type === 'open_list') {
    const hostErr = validateOpenListHost(draft.openlist_config.host);
    if (hostErr) {
      errors.openlist_host = hostErr;
    }
  } else if (!draft.account_id) {
    errors.account_id = '请选择所属授权账号';
  }
  if (!draft.drive_name.trim()) {
    errors.drive_name = '请填写网盘名称';
  }
  return errors;
}

export function hasEffectiveWatchAccountChanged(draft: EditDriveDraft): boolean {
  const oldEff = draft.original.watch_account_id || draft.original.account_id;
  const newEff = draft.watch_account_id || draft.account_id;
  return oldEff !== newEff && Boolean(draft.original.watch_channel_id);
}

export function isDriveNameChanged(draft: EditDriveDraft): boolean {
  return draft.drive_name.trim() !== draft.original.drive_name;
}

export function formatAccountOptionLabel(account: GoogleAccount): string {
  const authPrefix = account.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] ';
  const accessLabel = account.read_only_lock ? '只读锁' : '可读写';
  return `${authPrefix}${account.name} (${accessLabel})`;
}

export function buildUpdateDrivePayload(
  draft: EditDriveDraft,
  overrides?: UpdateDrivePayloadOverrides
) {
  if (draft.provider_type === 'open_list') {
    return {
      drive_name: draft.drive_name.trim(),
      remark: draft.remark.trim(),
      provider_type: 'open_list' as const,
      provider_config_json: JSON.stringify(sanitizeOpenListConfig(draft.openlist_config)),
    };
  }
  const pullConcurrencyMode = overrides?.pull_concurrency_mode ?? draft.pull_concurrency_mode;
  const safeDraftConcurrency = toSafeNonNegativeInt(draft.pull_concurrency);
  const defaultPullConcurrency =
    draft.pull_concurrency_mode === 'manual'
      ? Math.max(1, safeDraftConcurrency || 1)
      : safeDraftConcurrency;
  const pullConcurrency =
    overrides?.pull_concurrency !== undefined
      ? toSafeNonNegativeInt(overrides.pull_concurrency)
      : defaultPullConcurrency;

  return {
    account_id: draft.account_id,
    watch_account_id: draft.watch_account_id,
    pool_id: draft.pool_id,
    pull_concurrency_mode: pullConcurrencyMode,
    pull_concurrency: pullConcurrency,
    pull_stream_cap: toSafeNonNegativeInt(draft.pull_stream_cap),
    drive_name: draft.drive_name.trim(),
    remark: draft.remark.trim(),
  };
}
