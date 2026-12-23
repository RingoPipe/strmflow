const FREE_GOOGLE_GROUPS_SUFFIX = '@googlegroups.com';
const DEFAULT_FREE_GROUP_MANAGE_URL = 'https://groups.google.com/my-groups';

export function isFreeGoogleGroupEmail(groupEmail: string): boolean {
  return groupEmail.trim().toLowerCase().endsWith(FREE_GOOGLE_GROUPS_SUFFIX);
}

export function getFreeGroupManageUrl(groupEmail: string): string {
  const low = groupEmail.trim().toLowerCase();
  if (low.endsWith(FREE_GOOGLE_GROUPS_SUFFIX)) {
    const prefix = low.slice(0, -FREE_GOOGLE_GROUPS_SUFFIX.length);
    if (prefix) return `https://groups.google.com/g/${prefix}/members`;
  }
  return DEFAULT_FREE_GROUP_MANAGE_URL;
}
