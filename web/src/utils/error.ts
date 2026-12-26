export function getErrorMessage(err: unknown, fallback = '未知错误'): string {
  if (err instanceof Error) {
    return typeof err.message === 'string' && err.message.trim() ? err.message : fallback;
  }
  if (typeof err === 'string') {
    return err.trim() ? err : fallback;
  }
  if (err && typeof err === 'object') {
    try {
      if ('message' in err) {
        const msg = (err as { message?: unknown }).message;
        if (typeof msg === 'string') {
          return msg.trim() ? msg : fallback;
        }
      }
    } catch {
      return fallback;
    }
  }
  if (err === null || err === undefined) {
    return fallback;
  }
  if (typeof err === 'object') {
    try {
      const serialized = JSON.stringify(err);
      if (serialized && serialized !== '{}') {
        return serialized;
      }
    } catch {
      // fall through to String / fallback
    }
    return fallback;
  }
  try {
    const text = String(err);
    return text.trim() ? text : fallback;
  } catch {
    return fallback;
  }
}
