import type { ActiveJob } from '../types/common';
import type { DashboardMediaResp, OverviewResp } from '../types/dashboard';
import type { DashboardLayoutConfig } from '../types/dashboardLayout';
import type { AppConfig, UpdateApplyResult, UpdateStatusSnapshot } from '../types/config';
import { type ApiRequestOptions, pickRequestOptions, purgeLegacyStoredToken, req } from './client';

export const authApi = {
  authStatus: (opts?: ApiRequestOptions) =>
    req<{ auth_enabled: boolean; username?: string; brand_icon?: string }>(
      '/api/auth/status',
      pickRequestOptions(opts)
    ),
  login: (username: string, password: string, opts?: ApiRequestOptions) => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean; username: string }>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
      skipUnauthorizedHandler: true,
      ...pickRequestOptions(opts),
    });
  },
  logout: (opts?: ApiRequestOptions) => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean }>('/api/auth/logout', {
      method: 'POST',
      skipUnauthorizedHandler: true,
      ...pickRequestOptions(opts),
    });
  },
  getOverview: (opts?: ApiRequestOptions) =>
    req<OverviewResp>('/api/overview?summary=true', pickRequestOptions(opts)),
  listActiveJobs: (opts?: ApiRequestOptions) =>
    req<ActiveJob[]>('/api/jobs/active', pickRequestOptions(opts)),
  pauseJob: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/jobs/${encodeURIComponent(id)}/pause`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  resumeJob: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/jobs/${encodeURIComponent(id)}/resume`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  cancelJob: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/jobs/${encodeURIComponent(id)}/cancel`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  getConfig: (opts?: ApiRequestOptions) => req<AppConfig>('/api/config', pickRequestOptions(opts)),
  saveConfig: (cfg: AppConfig, opts?: ApiRequestOptions & { restore?: boolean }) =>
    req<AppConfig>(opts?.restore ? '/api/config?restore=true' : '/api/config', {
      method: 'PUT',
      body: JSON.stringify(cfg),
      ...pickRequestOptions(opts),
    }),
  getDashboardMedia: (
    opts?: ApiRequestOptions & { includeEmby?: boolean; force?: boolean; limit?: number }
  ) => {
    const params = new URLSearchParams();
    if (opts?.includeEmby === false) params.set('include_emby', 'false');
    if (opts?.force) params.set('force', 'true');
    if (typeof opts?.limit === 'number' && Number.isFinite(opts.limit)) {
      const normalizedLimit = Math.trunc(opts.limit);
      if (normalizedLimit > 0) {
        params.set('limit', String(normalizedLimit));
      }
    }
    const qs = params.toString();
    return req<DashboardMediaResp>(
      qs ? `/api/dashboard/media?${qs}` : '/api/dashboard/media',
      pickRequestOptions(opts)
    );
  },
  getDashboardLayout: (opts?: ApiRequestOptions) =>
    req<{ layout: DashboardLayoutConfig | null }>('/api/dashboard/layout', {
      skipUnauthorizedHandler: true,
      ...pickRequestOptions(opts),
    }),
  saveDashboardLayout: (layout: DashboardLayoutConfig, opts?: ApiRequestOptions) =>
    req<{ layout: DashboardLayoutConfig }>('/api/dashboard/layout', {
      method: 'PUT',
      body: JSON.stringify(layout),
      ...pickRequestOptions(opts),
    }),
  getUpdateStatus: (opts?: ApiRequestOptions & { channel?: string }) => {
    const qs = opts?.channel ? `?channel=${encodeURIComponent(opts.channel)}` : '';
    return req<UpdateStatusSnapshot>(`/api/system/update/status${qs}`, pickRequestOptions(opts));
  },
  checkUpdate: (channel?: string, opts?: ApiRequestOptions) =>
    req<UpdateStatusSnapshot>('/api/system/update/check', {
      method: 'POST',
      body: JSON.stringify(channel ? { channel } : {}),
      ...pickRequestOptions(opts),
    }),
  applyUpdate: (
    payload?: {
      channel?: string;
      allow_channel_switch?: boolean;
      force_while_busy?: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
    req<UpdateApplyResult>('/api/system/update/apply', {
      method: 'POST',
      body: JSON.stringify(payload || {}),
      ...pickRequestOptions(opts),
    }),
};
