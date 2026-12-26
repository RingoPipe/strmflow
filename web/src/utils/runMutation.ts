import { isAbortError, isUnauthorizedError } from '../api/client';
import { getErrorMessage } from './error';

export type MutationNotify = (type: 'success' | 'error' | 'info', msg: string) => void;

export interface RunMutationOptions {
  fallbackMessage?: string;
}

export async function runMutation<T>(
  fn: () => Promise<T>,
  notify: MutationNotify,
  options?: RunMutationOptions
): Promise<T | undefined> {
  try {
    return await fn();
  } catch (e: unknown) {
    if (isAbortError(e) || isUnauthorizedError(e)) {
      return undefined;
    }
    try {
      notify('error', getErrorMessage(e, options?.fallbackMessage));
    } catch {
      // Ignore notification sink failures so mutations never leak unhandled rejections
    }
    return undefined;
  }
}
