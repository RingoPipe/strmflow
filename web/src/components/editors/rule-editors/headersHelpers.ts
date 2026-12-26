function hasOwnKey(obj: Record<string, string>, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(obj, key);
}

function defineHeaderProp(target: Record<string, string>, key: string, value: string): void {
  Object.defineProperty(target, key, {
    value,
    enumerable: true,
    writable: true,
    configurable: true,
  });
}

export interface RenameHeaderResult {
  headers: Record<string, string>;
  collision: boolean;
}

export function tryRenameHeaderKey(
  headers: Record<string, string>,
  oldKey: string,
  newKey: string,
  val: string
): RenameHeaderResult {
  const current = headers ?? {};
  if (newKey !== oldKey && hasOwnKey(current, newKey)) {
    return { headers: current, collision: true };
  }
  const next: Record<string, string> = {};
  for (const [k, v] of Object.entries(current)) {
    defineHeaderProp(next, k === oldKey ? newKey : k, k === oldKey ? val : v);
  }
  return { headers: next, collision: false };
}

export function renameHeaderKey(
  headers: Record<string, string>,
  oldKey: string,
  newKey: string,
  val: string
): Record<string, string> {
  return tryRenameHeaderKey(headers, oldKey, newKey, val).headers;
}

export function setHeaderValue(
  headers: Record<string, string>,
  key: string,
  val: string
): Record<string, string> {
  const next: Record<string, string> = {};
  for (const [k, v] of Object.entries(headers ?? {})) {
    defineHeaderProp(next, k, v);
  }
  defineHeaderProp(next, key, val);
  return next;
}

export function addHeaderEntry(headers: Record<string, string>): Record<string, string> {
  const current = headers ?? {};
  let idx = Object.keys(current).length + 1;
  let key = `X-Header-${idx}`;
  while (hasOwnKey(current, key)) {
    idx++;
    key = `X-Header-${idx}`;
  }
  return setHeaderValue(current, key, '');
}

export function removeHeaderEntry(
  headers: Record<string, string>,
  keyToRemove: string
): Record<string, string> {
  const next: Record<string, string> = {};
  for (const [k, v] of Object.entries(headers ?? {})) {
    if (k !== keyToRemove) {
      defineHeaderProp(next, k, v);
    }
  }
  return next;
}
