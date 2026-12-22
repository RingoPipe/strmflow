import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import { RENAME_TEMPLATE_FIELDS, type RenameFieldMeta } from '../renameTemplateHelpers';

export const FIELD_META_MAP = new Map(RENAME_TEMPLATE_FIELDS.map((f) => [f.key, f]));

export const QUICK_SEPARATORS: Array<{ value: string; display: string; title: string }> = [
  { value: ' - ', display: '␣-␣', title: '空格-空格' },
  { value: '.', display: '.', title: '点号' },
  { value: ' ', display: '␣', title: '空格' },
  { value: ' (', display: '␣(', title: '空格左括号' },
  { value: ')', display: ')', title: '右括号' },
  { value: '[', display: '[', title: '左方括号' },
  { value: ']', display: ']', title: '右方括号' },
  { value: '-', display: '-', title: '连字符' },
];

export function visualizeSpaces(raw: string): string {
  return raw.replace(/ /g, '␣');
}

export function getActiveOverridableFields(tokens: FmRenameTemplateToken[]): RenameFieldMeta[] {
  const seen = new Set<string>();
  const list: RenameFieldMeta[] = [];
  for (const tok of tokens) {
    if (tok.kind !== 'field' || seen.has(tok.value)) continue;
    seen.add(tok.value);
    const meta = FIELD_META_MAP.get(tok.value);
    if (meta && meta.overridable !== false) {
      list.push(meta);
    }
  }
  return list;
}

export function hasEpisodeOrIndexField(tokens: FmRenameTemplateToken[]): boolean {
  return tokens.some(
    (t) =>
      t.kind === 'field' &&
      (t.value === 'season_episode' || t.value === 'episode' || t.value === 'index')
  );
}

export function hasAnyFieldOverride(fieldOverrides: Record<string, string>): boolean {
  return Object.values(fieldOverrides).some((v) => v.trim().length > 0);
}

export function createFieldTokenFromMeta(field: RenameFieldMeta): FmRenameTemplateToken {
  return {
    kind: 'field',
    value: field.key,
    prefix: field.defaultPrefix ?? '',
    suffix: field.defaultSuffix ?? '',
    optional: Boolean(field.defaultOptional),
  };
}

export function insertTokenBeforeExt(
  tokens: FmRenameTemplateToken[],
  tok: FmRenameTemplateToken
): { next: FmRenameTemplateToken[]; insertAt: number } {
  const extIdx = tokens.findIndex((t) => t.kind === 'field' && t.value === 'ext');
  const insertAt =
    tok.kind === 'field' && tok.value === 'ext'
      ? tokens.length
      : extIdx >= 0
        ? extIdx
        : tokens.length;
  const next = [...tokens.slice(0, insertAt), tok, ...tokens.slice(insertAt)];
  return { next, insertAt };
}

export function updateTokenAt(
  tokens: FmRenameTemplateToken[],
  idx: number,
  patch: Partial<FmRenameTemplateToken>
): FmRenameTemplateToken[] {
  return tokens.map((t, i) => (i === idx ? { ...t, ...patch } : t));
}

export function removeTokenAt(
  tokens: FmRenameTemplateToken[],
  idx: number
): { next: FmRenameTemplateToken[]; nextFocusIndex: number | null } {
  const next = tokens.filter((_, i) => i !== idx);
  return {
    next,
    nextFocusIndex: next.length > 0 ? Math.min(idx, next.length - 1) : null,
  };
}

export function moveTokenAt(
  tokens: FmRenameTemplateToken[],
  from: number,
  to: number
): FmRenameTemplateToken[] | null {
  if (
    !Number.isInteger(from) ||
    !Number.isInteger(to) ||
    from < 0 ||
    from >= tokens.length ||
    to < 0 ||
    to >= tokens.length ||
    from === to
  ) {
    return null;
  }
  const next = [...tokens];
  const [moved] = next.splice(from, 1);
  next.splice(to, 0, moved);
  return next;
}

export function parseDraggedTokenIndex(
  raw: string | undefined,
  dragIdx: number | null
): number | null {
  if (dragIdx !== null) return dragIdx;
  const trimmed = raw?.trim();
  const parsed = trimmed ? Number(trimmed) : Number.NaN;
  return Number.isInteger(parsed) ? parsed : null;
}
