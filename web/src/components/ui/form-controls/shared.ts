export const errorBorderCls =
  '!border-red-500 dark:!border-red-500 hover:!border-red-500 dark:hover:!border-red-400 focus:!border-red-600 dark:focus:!border-red-400 focus-visible:outline-focus-ring-danger';

export function mergeDescribedBy(...ids: (string | undefined)[]): string | undefined {
  const unique: string[] = [];
  for (const id of ids) {
    if (!id) continue;
    for (const token of id.split(/\s+/)) {
      if (token && !unique.includes(token)) {
        unique.push(token);
      }
    }
  }
  return unique.length > 0 ? unique.join(' ') : undefined;
}
