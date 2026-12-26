import type {
  DriveAdminCheckItem,
  GcpProjectBrief,
  OrgGroupBrief,
  SaCleanupReport,
  SaCleanupReq,
  SaProvisionRunReport,
  SaProvisionRunReq,
} from '../../types/accounts';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const saProvisionApi = {
  listGcpProjects: (accountId: string, projectId = '', opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams({ account_id: accountId });
    if (projectId) qs.set('project_id', projectId);
    return req<GcpProjectBrief[]>(
      `/api/sa-provision/gcp-projects?${qs.toString()}`,
      pickRequestOptions(opts)
    );
  },
  checkSaProvisionDrives: (
    payload: {
      drive_admin_account_id: string;
      drive_ids?: string[];
      pool_id?: string;
      candidate_emails?: string[];
    },
    opts?: ApiRequestOptions
  ) =>
    req<DriveAdminCheckItem[]>('/api/sa-provision/check-drives', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  runSaProvision: (payload: SaProvisionRunReq, opts?: ApiRequestOptions) =>
    req<SaProvisionRunReport>('/api/sa-provision/run', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  listOrgGroups: (accountId: string, opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams({ account_id: accountId });
    return req<OrgGroupBrief[]>(
      `/api/sa-provision/org-groups?${qs.toString()}`,
      pickRequestOptions(opts)
    );
  },
  listFreeGroups: (driveAdminAccountId = '', opts?: ApiRequestOptions) => {
    const qs = new URLSearchParams();
    if (driveAdminAccountId) qs.set('drive_admin_account_id', driveAdminAccountId);
    const suffix = qs.toString() ? `?${qs.toString()}` : '';
    return req<{ email: string; drive_names: string[]; source: string; manage_url: string }[]>(
      `/api/sa-provision/free-groups${suffix}`,
      pickRequestOptions(opts)
    );
  },
  cleanupSaProvision: (payload: SaCleanupReq, opts?: ApiRequestOptions) =>
    req<SaCleanupReport>('/api/sa-provision/cleanup', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
};
