import type { FmBatchRenameRule } from '../../../../types/filemanager';
import type { BatchRenameRuleState } from './batchRenameState';

function sanitizeNonNegativeInt(value: number | string, fallback: number, min = 0): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.trunc(n));
}

function sanitizeSignedInt(value: number | string, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.trunc(n);
}

function parseOptionalNonNegativeInt(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const n = Number(trimmed);
  if (!Number.isFinite(n)) return null;
  return Math.max(0, Math.trunc(n));
}

export function buildBatchRenameRulePayload(ruleState: BatchRenameRuleState): FmBatchRenameRule {
  const templateSeasonOverride = (ruleState.fieldOverrides.season ?? '')
    .trim()
    .replace(/^[sS]/, '');
  const season =
    ruleState.mode === 'template'
      ? parseOptionalNonNegativeInt(templateSeasonOverride)
      : parseOptionalNonNegativeInt(ruleState.season);

  return {
    mode: ruleState.mode,
    find: ruleState.find,
    replace: ruleState.replace,
    use_regex: ruleState.useRegex,
    case_sensitive: ruleState.caseSensitive,
    include_ext: ruleState.includeExt,
    prefix: ruleState.prefix,
    suffix: ruleState.suffix,
    trim_start: sanitizeNonNegativeInt(ruleState.trimStart, 0),
    trim_end: sanitizeNonNegativeInt(ruleState.trimEnd, 0),
    title: ruleState.title,
    season,
    ep_offset: sanitizeSignedInt(ruleState.epOffset, 0),
    ep_pad: sanitizeNonNegativeInt(ruleState.epPad, 2, 1),
    keep_tags: ruleState.keepTags,
    start_num: sanitizeNonNegativeInt(ruleState.startNum, 1, 0),
    step: sanitizeNonNegativeInt(ruleState.step, 1, 1),
    template: ruleState.mode === 'episode' ? ruleState.episodeTpl : ruleState.seqTpl,
    template_tokens: ruleState.mode === 'template' ? ruleState.templateTokens : undefined,
    field_overrides: ruleState.mode === 'template' ? ruleState.fieldOverrides : undefined,
  };
}
