import type { GoogleAccount } from '../../../types/accounts';
import type { DriveTreeController } from '../useDriveTree';

export type AddDriveField = 'account_id' | 'drive_id' | 'drive_name';
export type AddDriveDraft = DriveTreeController['newDrive'];
export type AddDriveFieldErrors = Partial<Record<AddDriveField, string>>;

export function isAddDriveDirty(
  showAddModal: boolean,
  newDrive: AddDriveDraft,
  defaultAccountId: string
): boolean {
  return (
    showAddModal &&
    (newDrive.drive_id !== '' ||
      newDrive.account_id !== defaultAccountId ||
      newDrive.watch_account_id !== '' ||
      newDrive.drive_name !== '' ||
      newDrive.remark !== '' ||
      newDrive.is_team_drive !== true)
  );
}

export function validateAddDriveDraft(newDrive: AddDriveDraft): AddDriveFieldErrors {
  return {
    account_id: !newDrive.account_id.trim() ? '请选择授权账号' : undefined,
    drive_id: !newDrive.drive_id.trim() ? '请填写 Drive ID' : undefined,
    drive_name: !newDrive.drive_name.trim() ? '请填写显示名称' : undefined,
  };
}

export function formatAddDriveAccountLabel(account: GoogleAccount): string {
  const prefix = account.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] ';
  return `${prefix}${account.name}`;
}
