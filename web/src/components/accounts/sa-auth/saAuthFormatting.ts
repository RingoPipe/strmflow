import type { GoogleAccount } from '../../../types/accounts';
import { getAccountScopeTags } from '../accountFilters';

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
