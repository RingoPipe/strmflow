const BUILD_RELOAD_GUARD_KEY = 'strmflow_auto_reloaded_build';
const MAX_TRACKED_SERVER_BUILDS = 16;

let observedServerBuildId: string | null = null;
const seenServerBuilds = new Set<string>();
const serverBuildChangeListeners = new Set<(nextBuild: string) => void>();

function readPersistedSeenBuilds(): string[] {
  if (typeof window === 'undefined') return [];
  try {
    const raw = window.sessionStorage?.getItem(BUILD_RELOAD_GUARD_KEY);
    if (!raw) return [];
    try {
      const parsed: unknown = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        return parsed
          .filter((item): item is string => typeof item === 'string' && item.trim().length > 0)
          .map((item) => item.trim())
          .slice(-MAX_TRACKED_SERVER_BUILDS);
      }
    } catch {
      // Support legacy single-string sessionStorage value from earlier builds.
    }
    const trimmed = raw.trim();
    return trimmed ? [trimmed] : [];
  } catch {
    // Ignore storage access errors in restricted browsing contexts.
    return [];
  }
}

function trackSeenBuild(buildId: string): void {
  if (seenServerBuilds.has(buildId)) {
    seenServerBuilds.delete(buildId);
  }
  seenServerBuilds.add(buildId);
  while (seenServerBuilds.size > MAX_TRACKED_SERVER_BUILDS) {
    const oldest = seenServerBuilds.values().next().value;
    if (oldest === undefined) break;
    seenServerBuilds.delete(oldest);
  }
}

function persistSeenBuilds(): void {
  if (typeof window === 'undefined') return;
  try {
    const list = Array.from(seenServerBuilds).slice(-MAX_TRACKED_SERVER_BUILDS);
    window.sessionStorage?.setItem(BUILD_RELOAD_GUARD_KEY, JSON.stringify(list));
  } catch {
    // Ignore storage access errors in restricted browsing contexts.
  }
}

export function subscribeServerBuildChange(listener: (nextBuild: string) => void): () => void {
  serverBuildChangeListeners.add(listener);
  return () => {
    serverBuildChangeListeners.delete(listener);
  };
}

export function reloadForServerBuild(): void {
  if (typeof window === 'undefined') return;
  const doReload = () => {
    window.location.reload();
  };
  try {
    if (typeof caches !== 'undefined' && typeof caches.keys === 'function') {
      void caches
        .keys()
        .then((keys) => Promise.all(keys.map((key) => caches.delete(key))))
        .catch(() => undefined)
        .finally(doReload);
      return;
    }
  } catch {
    // Ignore Cache API errors and reload directly.
  }
  doReload();
}

export function handleServerBuildHeader(buildHeader: string | null | undefined): void {
  const nextBuild = buildHeader?.trim();
  if (!nextBuild) return;
  if (observedServerBuildId === null) {
    for (const persisted of readPersistedSeenBuilds()) {
      trackSeenBuild(persisted);
    }
    observedServerBuildId = nextBuild;
    trackSeenBuild(nextBuild);
    return;
  }
  if (observedServerBuildId === nextBuild) {
    return;
  }
  observedServerBuildId = nextBuild;
  if (seenServerBuilds.has(nextBuild)) {
    return;
  }
  trackSeenBuild(nextBuild);
  persistSeenBuilds();
  for (const listener of Array.from(serverBuildChangeListeners)) {
    try {
      listener(nextBuild);
    } catch {
      // Isolate listener errors so successful API responses still resolve.
    }
  }
}

export function resetServerBuildTrackerForTest(): void {
  observedServerBuildId = null;
  seenServerBuilds.clear();
}
