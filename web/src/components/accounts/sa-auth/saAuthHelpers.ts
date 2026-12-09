import type { DriveAdminCheckItem, GoogleAccount, SaProvisionAuthMode } from '../../../types';
import { getAccountScopeTags } from '../accountFilters';
import type {
  SaAuthPayload,
  SaAuthPayloadInput,
  SaAuthValidationInput,
  SaDriveRoleOption,
} from './types';

export interface PoolModalAuthModeOption {
  key: Exclude<SaProvisionAuthMode, 'generate_only'>;
  label: string;
}

export interface WizardAuthModeOption {
  key: SaProvisionAuthMode;
  title: string;
  hint: string;
}

export interface DriveRoleOptionItem {
  key: SaDriveRoleOption;
  label: string;
}

export const POOL_MODAL_AUTH_MODES: readonly PoolModalAuthModeOption[] = [
  { key: 'org_group', label: '模式 1 · 域名组织群组 API' },
  { key: 'free_group', label: '模式 2 · 免费群组 (@googlegroups)' },
  { key: 'direct_sa', label: '模式 3 · 管理员直加 SA' },
] as const;

export const WIZARD_AUTH_MODES: readonly WizardAuthModeOption[] = [
  {
    key: 'org_group',
    title: '域名组织群组',
    hint: 'API 自动拉入自域名群组',
  },
  {
    key: 'free_group',
    title: '免费 Google 群组',
    hint: '生成 10 个一批复制清单',
  },
  {
    key: 'direct_sa',
    title: '管理员直加共享盘',
    hint: '由管理员直加 SA 至共享盘',
  },
  {
    key: 'generate_only',
    title: '仅建号不授权',
    hint: '仅签发 SA 并入号池',
  },
] as const;

export const POOL_MODAL_DRIVE_ROLE_OPTIONS: readonly DriveRoleOptionItem[] = [
  { key: 'reader', label: '查看者 (Viewer · 只读拉树与拉元数据)' },
  { key: 'fileOrganizer', label: '内容管理员 (Content Manager · 可去重与回传)' },
  { key: 'contributor', label: '贡献者 (Contributor · 仅可读/上传)' },
] as const;

export const WIZARD_DRIVE_ROLE_OPTIONS: readonly DriveRoleOptionItem[] = [
  { key: 'reader', label: '查看者 (Viewer · 只读拉树/拉元数据)' },
  { key: 'fileOrganizer', label: '内容管理员 (Content Manager · 可去重/回传)' },
  { key: 'contributor', label: '贡献者 (Contributor · 仅可读/上传)' },
] as const;

export interface ParsedFreeGroupEmail {
  trimmed: string;
  isFreeGroupEmail: boolean;
  slug: string;
  manageUrl: string;
}

export function parseFreeGroupEmail(groupEmail: string): ParsedFreeGroupEmail {
  const trimmed = groupEmail.trim();
  const atIndex = trimmed.indexOf('@');
  const isFreeGroupEmail = trimmed.toLowerCase().endsWith('@googlegroups.com') && atIndex > 0;
  const slug = isFreeGroupEmail ? trimmed.slice(0, atIndex) : '';
  const manageUrl = isFreeGroupEmail
    ? `https://groups.google.com/g/${encodeURIComponent(slug)}/members`
    : 'https://groups.google.com/my-groups';

  return {
    trimmed,
    isFreeGroupEmail,
    slug,
    manageUrl,
  };
}

export function formatFreeGroupDriveLabel(driveNames: string[]): string {
  if (driveNames.length === 0) return '历史使用';
  const head = driveNames.slice(0, 2).join('、');
  return driveNames.length > 2 ? `已在 ${head} 等 ${driveNames.length} 盘` : `已在 ${head}`;
}

export function formatOAuthAccountOptionLabel(
  account: GoogleAccount,
  includeScopeTags: boolean
): string {
  const base = `${account.name} (${account.email})`;
  if (!includeScopeTags) return base;
  const tags = getAccountScopeTags(account);
  return tags.length > 0 ? `${base} [${tags.join('/')}]` : base;
}

export function toggleDriveSelection(selectedDriveIds: string[], driveId: string): string[] {
  return selectedDriveIds.includes(driveId)
    ? selectedDriveIds.filter((id) => id !== driveId)
    : [...selectedDriveIds, driveId];
}

export function buildDriveCheckMap(
  driveChecks: DriveAdminCheckItem[]
): Map<string, DriveAdminCheckItem> {
  const map = new Map<string, DriveAdminCheckItem>();
  driveChecks.forEach((item) => map.set(item.drive_id, item));
  return map;
}

export type DriveCheckBadgeTone = 'error' | 'warning' | 'ok';

export function getDriveCheckBadgeTone(check: DriveAdminCheckItem): DriveCheckBadgeTone {
  if (check.error || !check.can_manage_members) return 'error';
  if (check.total_members > 550) return 'warning';
  return 'ok';
}

export function validateOrgGroupLoadAccount(accountId: string): string | null {
  if (!accountId) return '请先选择域名群组管理员账号';
  return null;
}

export function validateDriveCheckAccount(accountId: string): string | null {
  if (!accountId) return '请先选择共享盘管理员 OAuth 账号后再执行水位预检';
  return null;
}

export interface DriveCheckRequestPayload {
  drive_admin_account_id: string;
  drive_ids: string[] | undefined;
  pool_id: string | undefined;
}

export function buildDriveCheckPayload(params: {
  driveAdminAccountId: string;
  selectedDriveIds: string[];
  checkPoolId?: string;
}): DriveCheckRequestPayload {
  return {
    drive_admin_account_id: params.driveAdminAccountId,
    drive_ids: params.selectedDriveIds.length > 0 ? params.selectedDriveIds : undefined,
    pool_id: params.checkPoolId || undefined,
  };
}

export function validateSaAuthConfig(input: SaAuthValidationInput): string | null {
  if (input.authMode === 'org_group') {
    if (!input.orgGroupAccountId) {
      return '域名组织群组模式请选择域名群组管理员 OAuth 账号';
    }
    if (!input.groupEmail.trim()) {
      return '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）';
    }
  }

  if (input.authMode === 'direct_sa') {
    if (!input.driveAdminAccountId) {
      return '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号';
    }
    if (input.selectedDriveIds.length === 0) {
      return '请至少勾选 1 个目标共享盘';
    }
  }

  return null;
}

export function buildSaAuthPayload(input: SaAuthPayloadInput): SaAuthPayload {
  const isGenerateOnly = input.authMode === 'generate_only';
  const driveAdminAccountId = isGenerateOnly ? '' : input.driveAdminAccountId;
  const driveIds = driveAdminAccountId ? input.selectedDriveIds : [];

  return {
    auth_mode: input.authMode,
    org_group_account_id: input.authMode === 'org_group' ? input.orgGroupAccountId : '',
    group_email: isGenerateOnly || input.authMode === 'direct_sa' ? '' : input.groupEmail.trim(),
    group_name: input.authMode === 'org_group' ? (input.groupName ?? '').trim() : '',
    create_group_if_missing:
      input.authMode === 'org_group' ? (input.createGroupIfMissing ?? true) : false,
    drive_admin_account_id: driveAdminAccountId,
    drive_ids: driveIds,
    drive_role: input.driveRole,
    grant_group_to_drives: Boolean(driveAdminAccountId && driveIds.length > 0),
  };
}
