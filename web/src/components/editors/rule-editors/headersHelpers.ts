export function renameHeaderKey(
  headers: Record<string, string>,
  oldKey: string,
  newKey: string,
  val: string
): Record<string, string> {
  const next: Record<string, string> = {};
  for (const [k, v] of Object.entries(headers ?? {})) {
    next[k === oldKey ? newKey : k] = k === oldKey ? val : v;
  }
  return next;
}

export function addHeaderEntry(headers: Record<string, string>): Record<string, string> {
  const current = headers ?? {};
  let idx = Object.keys(current).length + 1;
  let key = `X-Header-${idx}`;
  while (key in current) {
    idx++;
    key = `X-Header-${idx}`;
  }
  return { ...current, [key]: '' };
}

export function removeHeaderEntry(
  headers: Record<string, string>,
  keyToRemove: string
): Record<string, string> {
  const next = { ...(headers ?? {}) };
  delete next[keyToRemove];
  return next;
}
