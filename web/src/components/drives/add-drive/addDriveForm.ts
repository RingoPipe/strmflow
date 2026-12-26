import type { GoogleAccount } from '../../../types/accounts';
import { validateOpenListHost } from '../driveHelpers';
import type { DriveTreeController } from '../useDriveTree';

export type AddDriveField = 'account_id' | 'drive_id' | 'drive_name' | 'openlist_host';
export type AddDriveDraft = DriveTreeController['newDrive'];
export type AddDriveFieldErrors = Partial<Record<AddDriveField, string>>;

function validateDriveId(rawId: string, required: boolean): string | undefined {
  const trimmed = rawId.trim();
  if (!trimmed) {
    return required ? '请填写 Drive ID' : undefined;
  }
  if (/[\s/]/.test(trimmed)) {
    return 'Drive ID 不能包含空格或斜杠';
  }
  return undefined;
}

export function isAddDriveDirty(
  showAddModal: boolean,
  newDrive: AddDriveDraft,
  defaultAccountId: string
): boolean {
  return (
    showAddModal &&
    (newDrive.provider_type !== 'google_drive' ||
      newDrive.openlist_config.host !== '' ||
      newDrive.openlist_config.token !== '' ||
      newDrive.openlist_config.root_path !== '/' ||
      newDrive.drive_id !== '' ||
      newDrive.account_id !== defaultAccountId ||
      newDrive.watch_account_id !== '' ||
      newDrive.drive_name !== '' ||
      newDrive.remark !== '' ||
      newDrive.is_team_drive !== true)
  );
}

export function validateAddDriveDraft(newDrive: AddDriveDraft): AddDriveFieldErrors {
  if (newDrive.provider_type === 'open_list') {
    return {
      openlist_host: validateOpenListHost(newDrive.openlist_config.host),
      drive_name: !newDrive.drive_name.trim() ? '请填写显示名称' : undefined,
      drive_id: validateDriveId(newDrive.drive_id, false),
    };
  }
  return {
    account_id: !newDrive.account_id.trim() ? '请选择授权账号' : undefined,
    drive_id: validateDriveId(newDrive.drive_id, true),
    drive_name: !newDrive.drive_name.trim() ? '请填写显示名称' : undefined,
  };
}

export function formatAddDriveAccountLabel(account: GoogleAccount): string {
  const prefix = account.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] ';
  return `${prefix}${account.name}`;
}
