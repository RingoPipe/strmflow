import { lazy, type LazyExoticComponent } from 'react';

type LazyComponentConstraint = Parameters<typeof lazy>[0] extends () => Promise<{
  default: infer C;
}>
  ? C
  : never;

const CHUNK_LOAD_ERROR_PATTERNS = [
  'failed to fetch dynamically imported module',
  'importing a module script failed',
  'error loading dynamically imported module',
  'loading chunk',
  'loading css chunk',
];

const DEFAULT_MAX_AUTO_RETRIES = 0;
const DEFAULT_MAX_RETRIES = 5;

export interface RetryableLazyOptions {
  maxAutoRetries?: number;
  maxRetries?: number;
  retryDelayMs?: number;
}

export interface RetryableLazyComponent<T extends LazyComponentConstraint> {
  getComponent: () => LazyExoticComponent<T>;
  reset: () => void;
  getFailureCount: () => number;
  canRetry: () => boolean;
}

export function isChunkLoadError(error: unknown): boolean {
  if (!(error instanceof Error)) {
    return false;
  }
  if (error.name === 'ChunkLoadError') {
    return true;
  }
  const msg = error.message.toLowerCase();
  return CHUNK_LOAD_ERROR_PATTERNS.some((pattern) => msg.includes(pattern));
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

export function createRetryableLazy<T extends LazyComponentConstraint>(
  loader: () => Promise<{ default: T }>,
  options: RetryableLazyOptions = {}
): RetryableLazyComponent<T> {
  const maxAutoRetries = Math.max(0, options.maxAutoRetries ?? DEFAULT_MAX_AUTO_RETRIES);
  const maxRetries = Math.max(1, options.maxRetries ?? DEFAULT_MAX_RETRIES);
  const retryDelayMs = Math.max(0, options.retryDelayMs ?? 0);

  let consecutiveFailures = 0;

  const invokeLoader = async (): Promise<{ default: T }> => {
    if (consecutiveFailures >= maxRetries) {
      throw new Error('模块多次加载失败，请刷新页面后重试');
    }

    let autoAttempt = 0;
    for (;;) {
      try {
        const mod = await Promise.resolve().then(() => loader());
        if (!mod || typeof mod !== 'object' || !('default' in mod) || !mod.default) {
          throw new Error('模块加载结果无效，请刷新页面后重试');
        }
        consecutiveFailures = 0;
        return mod;
      } catch (error) {
        if (isChunkLoadError(error) && autoAttempt < maxAutoRetries) {
          autoAttempt += 1;
          if (retryDelayMs > 0) {
            await delay(retryDelayMs);
          }
          continue;
        }
        consecutiveFailures += 1;
        throw error;
      }
    }
  };

  let Component = lazy(invokeLoader);

  return {
    getComponent: () => Component,
    reset: () => {
      Component = lazy(invokeLoader);
    },
    getFailureCount: () => consecutiveFailures,
    canRetry: () => consecutiveFailures < maxRetries,
  };
}
