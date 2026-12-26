import type { ActiveJob } from '../types/common';
import type { DashboardMediaResp, OverviewResp } from '../types/dashboard';
import type { AppConfig, UpdateApplyResult, UpdateStatusSnapshot } from '../types/config';
import { type ApiRequestOptions, purgeLegacyStoredToken, req } from './client';

export const authApi = {
  authStatus: (opts?: ApiRequestOptions) =>
    req<{ auth_enabled: boolean; username?: string; brand_icon?: string }>('/api/auth/status', {
      signal: opts?.signal,
      timeoutMs: opts?.timeoutMs,
    }),
  login: (username: string, password: string) => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean; username: string }>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
      skipUnauthorizedHandler: true,
    });
  },
  logout: () => {
    purgeLegacyStoredToken();
    return req<{ ok: boolean }>('/api/auth/logout', {
      method: 'POST',
      skipUnauthorizedHandler: true,
    });
  },
  getOverview: (opts?: ApiRequestOptions) =>
    req<OverviewResp>('/api/overview?summary=true', {
      signal: opts?.signal,
      timeoutMs: opts?.timeoutMs,
    }),
  listActiveJobs: (opts?: ApiRequestOptions) =>
    req<ActiveJob[]>('/api/jobs/active', { signal: opts?.signal, timeoutMs: opts?.timeoutMs }),
  pauseJob: (id: string) => req(`/api/jobs/${encodeURIComponent(id)}/pause`, { method: 'POST' }),
  resumeJob: (id: string) => req(`/api/jobs/${encodeURIComponent(id)}/resume`, { method: 'POST' }),
  cancelJob: (id: string) => req(`/api/jobs/${encodeURIComponent(id)}/cancel`, { method: 'POST' }),
  getConfig: (opts?: ApiRequestOptions) =>
    req<AppConfig>('/api/config', { signal: opts?.signal, timeoutMs: opts?.timeoutMs }),
  saveConfig: (cfg: AppConfig, opts?: { restore?: boolean }) =>
    req<AppConfig>(opts?.restore ? '/api/config?restore=true' : '/api/config', {
      method: 'PUT',
      body: JSON.stringify(cfg),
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
    return req<DashboardMediaResp>(qs ? `/api/dashboard/media?${qs}` : '/api/dashboard/media', {
      signal: opts?.signal,
    });
  },
  getUpdateStatus: (opts?: ApiRequestOptions & { channel?: string }) => {
    const qs = opts?.channel ? `?channel=${encodeURIComponent(opts.channel)}` : '';
    return req<UpdateStatusSnapshot>(`/api/system/update/status${qs}`, {
      signal: opts?.signal,
    });
  },
  checkUpdate: (channel?: string) =>
    req<UpdateStatusSnapshot>('/api/system/update/check', {
      method: 'POST',
      body: JSON.stringify(channel ? { channel } : {}),
    }),
  applyUpdate: (payload?: {
    channel?: string;
    allow_channel_switch?: boolean;
    force_while_busy?: boolean;
  }) =>
    req<UpdateApplyResult>('/api/system/update/apply', {
      method: 'POST',
      body: JSON.stringify(payload || {}),
    }),
};
