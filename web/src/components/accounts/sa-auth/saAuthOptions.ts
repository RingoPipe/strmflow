import type { SaProvisionAuthMode } from '../../../types/accounts';
import type { SaDriveRoleOption } from './types';

interface PoolModalAuthModeOption {
  key: Exclude<SaProvisionAuthMode, 'generate_only'>;
  label: string;
}

interface WizardAuthModeOption {
  key: SaProvisionAuthMode;
  title: string;
  hint: string;
}

interface DriveRoleOptionItem {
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
