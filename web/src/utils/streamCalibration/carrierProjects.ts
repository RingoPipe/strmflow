import type { GoogleAccount } from '../../types/accounts';

export function extractGcpProjectFromSaEmail(email: string): string | null {
  const m = (email || '')
    .trim()
    .toLowerCase()
    .match(/^[^\s@]+@([a-z0-9-]+)\.iam\.gserviceaccount\.com$/);
  return m ? m[1] : null;
}

export function countDistinctProjects(accounts: GoogleAccount[]): number {
  const set = new Set<string>();
  for (const a of accounts) {
    if (!a.enabled) continue;
    if (a.auth_type === 'service_account') {
      const pid = (a.sa_project_id || '').trim().toLowerCase();
      if (pid) {
        set.add(`gcp:${pid}`);
      } else {
        const inferred = extractGcpProjectFromSaEmail(a.email);
        set.add(inferred ? `gcp:${inferred}` : `sa:${a.id}`);
      }
    } else {
      const cid = (a.client_id || '').trim();
      set.add(cid ? `oauth:${cid}` : `oauth:${a.id}`);
    }
  }
  return Math.max(1, set.size);
}
