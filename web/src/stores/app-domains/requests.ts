import { isAbortError, isUnauthorizedError } from '../../api/client';
import { getErrorMessage } from '../../utils/error';
import { notify } from '../toastStore';
import {
  ALL_REQUEST_KEYS,
  BACKGROUND_ERROR_COOLDOWN_MS,
  DOMAIN_LABELS,
  type AppDomainKey,
  type RequestKey,
} from './types';

const controllers = new Map<RequestKey, AbortController>();
const reqSeq: Record<RequestKey, number> = {
  overview: 0,
  config: 0,
  accounts: 0,
  drives: 0,
  tasks: 0,
  approvals: 0,
  bootstrap: 0,
};
let lastErrorToastAt: Partial<Record<AppDomainKey, number>> = {};
let requestSessionEpoch = 0;

export function getRequestSessionEpoch(): number {
  return requestSessionEpoch;
}

function linkExternalSignal(ctrl: AbortController, externalSignal?: AbortSignal): () => void {
  if (!externalSignal) return () => {};
  if (externalSignal.aborted) {
    ctrl.abort();
    return () => {};
  }
  const onAbort = () => {
    ctrl.abort();
  };
  externalSignal.addEventListener('abort', onAbort, { once: true });
  return () => {
    externalSignal.removeEventListener('abort', onAbort);
  };
}

export function startDomainRequest(domain: AppDomainKey, externalSignal?: AbortSignal) {
  controllers.get(domain)?.abort();
  const ctrl = new AbortController();
  controllers.set(domain, ctrl);
  const seq = ++reqSeq[domain];
  const unlink = linkExternalSignal(ctrl, externalSignal);

  const cleanup = () => {
    unlink();
    if (controllers.get(domain) === ctrl) {
      controllers.delete(domain);
    }
  };

  const isStale = () => seq !== reqSeq[domain] || ctrl.signal.aborted;

  return { ctrl, seq, cleanup, isStale };
}

export function startBootstrapRequest(externalSignal?: AbortSignal) {
  for (const key of ALL_REQUEST_KEYS) {
    controllers.get(key)?.abort();
    controllers.delete(key);
  }

  const ctrl = new AbortController();
  controllers.set('bootstrap', ctrl);
  const unlink = linkExternalSignal(ctrl, externalSignal);

  const bootSeq = ++reqSeq.bootstrap;
  const domainSeqs: Record<AppDomainKey, number> = {
    overview: ++reqSeq.overview,
    config: ++reqSeq.config,
    accounts: ++reqSeq.accounts,
    drives: ++reqSeq.drives,
    tasks: ++reqSeq.tasks,
    approvals: ++reqSeq.approvals,
  };

  const cleanup = () => {
    unlink();
    if (controllers.get('bootstrap') === ctrl) {
      controllers.delete('bootstrap');
    }
  };

  const isBootstrapCurrent = () => bootSeq === reqSeq.bootstrap;
  const isBootstrapStale = () => !isBootstrapCurrent() || ctrl.signal.aborted;
  const isDomainCurrent = (domain: AppDomainKey) => reqSeq[domain] === domainSeqs[domain];

  return {
    ctrl,
    cleanup,
    isBootstrapCurrent,
    isBootstrapStale,
    isDomainCurrent,
  };
}

export function clearDomainErrorToast(domain: AppDomainKey): void {
  delete lastErrorToastAt[domain];
}

export function handleDomainError(
  domain: AppDomainKey,
  e: unknown,
  options?: { throttle?: boolean }
): void {
  if (isAbortError(e) || isUnauthorizedError(e)) return;
  if (options?.throttle) {
    const now = Date.now();
    const lastAt = lastErrorToastAt[domain];
    if (lastAt !== undefined && now - lastAt < BACKGROUND_ERROR_COOLDOWN_MS) {
      return;
    }
    lastErrorToastAt[domain] = now;
  }
  const detail = getErrorMessage(e, '请稍后重试');
  notify('error', `刷新${DOMAIN_LABELS[domain]}失败: ${detail}`);
}

export function invalidateDomainRequest(domain: AppDomainKey): void {
  controllers.get(domain)?.abort();
  controllers.delete(domain);
  reqSeq[domain] += 1;
}

export function abortAppDomainRequests(): void {
  for (const ctrl of controllers.values()) {
    ctrl.abort();
  }
  controllers.clear();
}

export function resetRequestTracking(): void {
  requestSessionEpoch += 1;
  abortAppDomainRequests();
  for (const key of ALL_REQUEST_KEYS) {
    reqSeq[key] += 1;
  }
  lastErrorToastAt = {};
}
