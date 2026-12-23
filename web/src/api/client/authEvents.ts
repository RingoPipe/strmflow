const LEGACY_TOKEN_KEY = 'strmflow_token';

const unauthorizedListeners = new Set<() => void>();
let unauthorizedNotified = false;

export function purgeLegacyStoredToken(): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(LEGACY_TOKEN_KEY);
    }
  } catch {
    // Ignore storage access errors in restricted browsing contexts
  }
}

purgeLegacyStoredToken();

export function subscribeUnauthorized(listener: () => void): () => void {
  unauthorizedListeners.add(listener);
  return () => {
    unauthorizedListeners.delete(listener);
  };
}

export function notifyUnauthorized(): void {
  if (unauthorizedNotified) return;
  unauthorizedNotified = true;
  queueMicrotask(() => {
    unauthorizedNotified = false;
  });
  for (const listener of Array.from(unauthorizedListeners)) {
    try {
      listener();
    } catch {
      // Isolate listener errors so req() still rejects with ApiError(401)
    }
  }
}
