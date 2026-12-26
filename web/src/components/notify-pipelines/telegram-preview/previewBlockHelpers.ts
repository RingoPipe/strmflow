export function sanitizePreviewHref(raw: string): string {
  const trimmed = raw.trim();
  if (/^(?:https?:\/\/|tg:\/\/|mailto:)/i.test(trimmed)) {
    return trimmed;
  }
  return '#';
}

export function normalizePreCodeLines(text: string): string[] {
  return text.replace(/^\n/, '').replace(/\n$/, '').split('\n');
}
