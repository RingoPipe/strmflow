import { accountsApi } from '../../api/accounts';
import { authApi } from '../../api/auth';
import { isAbortError, isUnauthorizedError } from '../../api/client';
import { drivesApi } from '../../api/drives';
import { logsApi } from '../../api/logs';
import { tasksApi } from '../../api/tasks';
import { getErrorMessage } from '../../utils/error';
import { setOverviewSnapshot } from '../overviewStore';
import { seedSseLogs } from '../sseLogStore';
import { notify } from '../toastStore';
import { resetRequestTracking, startBootstrapRequest } from './requests';
import { patchDomainState, resetDomainSnapshots } from './state';
import { DEFAULT_BOOTSTRAP_ERROR, type AppDomainsStatePatch, type BootstrapResult } from './types';

export async function bootstrapAll(signal?: AbortSignal): Promise<BootstrapResult> {
  const { ctrl, cleanup, isBootstrapCurrent, isBootstrapStale, isDomainCurrent } =
    startBootstrapRequest(signal);

  if (isBootstrapStale()) {
    cleanup();
    return { ok: false, error: null, unauthorized: false, aborted: true };
  }

  patchDomainState({ bootstrapping: true, bootstrapError: null });

  try {
    const settled = await Promise.allSettled([
      authApi.getOverview({ signal: ctrl.signal }),
      authApi.getConfig({ signal: ctrl.signal }),
      accountsApi.listAccounts({ signal: ctrl.signal }),
      accountsApi.listPools({ signal: ctrl.signal }),
      drivesApi.listDrives({ signal: ctrl.signal }),
      tasksApi.listTasks({ signal: ctrl.signal }),
      tasksApi.listApprovals({ signal: ctrl.signal }),
      logsApi.getLogs({ signal: ctrl.signal }),
    ]);

    if (isBootstrapStale()) {
      return { ok: false, error: null, unauthorized: false, aborted: true };
    }

    if (settled.some((r) => r.status === 'rejected' && isUnauthorizedError(r.reason))) {
      patchDomainState({ bootstrapError: null });
      return { ok: false, error: null, unauthorized: true, aborted: false };
    }

    const [ovRes, cfgRes, accsRes, poolRes, drvsRes, tsksRes, appsRes, logsRes] = settled;

    if (cfgRes.status === 'rejected') {
      if (isAbortError(cfgRes.reason)) {
        return { ok: false, error: null, unauthorized: false, aborted: true };
      }
      const message = getErrorMessage(cfgRes.reason, DEFAULT_BOOTSTRAP_ERROR);
      patchDomainState({ bootstrapError: message });
      return { ok: false, error: message, unauthorized: false, aborted: false };
    }

    const nextState: AppDomainsStatePatch = { bootstrapError: null };

    if (isDomainCurrent('config')) {
      nextState.config = cfgRes.value;
    }

    const degradedDomains: string[] = [];
    const recordDegraded = (label: string, reason: unknown) => {
      if (isAbortError(reason) || isUnauthorizedError(reason)) return;
      degradedDomains.push(label);
    };

    if (ovRes.status === 'fulfilled') {
      if (isDomainCurrent('overview')) {
        setOverviewSnapshot(ovRes.value);
      }
    } else {
      recordDegraded('概览', ovRes.reason);
    }

    if (accsRes.status === 'fulfilled') {
      if (isDomainCurrent('accounts')) {
        nextState.accounts = accsRes.value;
      }
    } else {
      recordDegraded('账号', accsRes.reason);
    }

    if (poolRes.status === 'fulfilled') {
      if (isDomainCurrent('accounts')) {
        nextState.pools = poolRes.value.pools || [];
        nextState.accountHealth = poolRes.value.health || [];
        nextState.accountDriveRoles = poolRes.value.drive_roles || [];
      }
    } else {
      recordDegraded('账号池', poolRes.reason);
    }

    if (drvsRes.status === 'fulfilled') {
      if (isDomainCurrent('drives')) {
        nextState.drives = drvsRes.value;
      }
    } else {
      recordDegraded('云盘', drvsRes.reason);
    }

    if (tsksRes.status === 'fulfilled') {
      if (isDomainCurrent('tasks')) {
        nextState.tasks = tsksRes.value;
      }
    } else {
      recordDegraded('同步任务', tsksRes.reason);
    }

    if (appsRes.status === 'fulfilled') {
      if (isDomainCurrent('approvals')) {
        nextState.approvals = appsRes.value;
      }
    } else {
      recordDegraded('待确认删除', appsRes.reason);
    }

    if (logsRes.status === 'fulfilled') {
      seedSseLogs(logsRes.value);
    } else {
      recordDegraded('运行日志', logsRes.reason);
    }

    if (degradedDomains.length > 0) {
      notify('error', `部分数据加载失败（${degradedDomains.join('、')}），请稍后重试`);
    }

    patchDomainState(nextState);
    return { ok: true, error: null, unauthorized: false, aborted: false };
  } finally {
    cleanup();
    if (isBootstrapCurrent()) {
      patchDomainState({ bootstrapping: false });
    }
  }
}

export function resetAppDomainsStore(): void {
  resetRequestTracking();
  resetDomainSnapshots();
}
