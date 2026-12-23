import { useSyncExternalStore } from 'react';
import { getToasts, subscribeToasts } from './toast/state';
import type { ToastMsg } from './toast/types';

export type { NotifyOptions, ToastMsg, ToastType } from './toast/types';
export {
  TOAST_AUTO_DISMISS_MS,
  TOAST_CLOSE_ANIMATION_MS,
  TOAST_ERROR_AUTO_DISMISS_MS,
  TOAST_RESUME_MIN_MS,
} from './toast/types';
export { getPendingToastTimerCount } from './toast/timers';
export {
  clearAllToasts,
  dismissToast,
  getToasts,
  notify,
  pauseToast,
  resetToastStore,
  resumeToast,
} from './toast/state';

export function useToasts(): ToastMsg[] {
  return useSyncExternalStore(subscribeToasts, getToasts, getToasts);
}
