import type { GoogleAccount } from '../../../types/accounts';
import type { DriveTreeController } from '../useDriveTree';

export type AddDriveField = 'account_id' | 'drive_id' | 'drive_name' | 'openlist_host';
export type AddDriveDraft = DriveTreeController['newDrive'];
export type AddDriveFieldErrors = Partial<Record<AddDriveField, string>>;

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
    const host = newDrive.openlist_config.host.trim();
    return {
      openlist_host: !host
        ? '请填写 OpenList 服务地址'
        : !/^https?:\/\//i.test(host)
          ? '服务地址需以 http:// 或 https:// 开头'
          : undefined,
      drive_name: !newDrive.drive_name.trim() ? '请填写显示名称' : undefined,
    };
  }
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
