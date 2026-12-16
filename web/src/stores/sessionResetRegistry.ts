type SessionResetHandler = () => void;

const handlers = new Set<SessionResetHandler>();

export function registerSessionResetHandler(handler: SessionResetHandler): () => void {
  handlers.add(handler);
  return () => {
    handlers.delete(handler);
  };
}

export function runSessionResetHandlers(): void {
  for (const handler of Array.from(handlers)) {
    try {
      handler();
    } catch {
      // Isolate individual reset handler failures so remaining cleanup still runs
    }
  }
}
