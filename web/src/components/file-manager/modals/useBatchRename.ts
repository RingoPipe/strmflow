import { useEffect, useMemo, useReducer } from 'react';
import type {
  FmBatchRenamePreviewRow,
  FmBatchRenameRule,
  FmEntry,
  FmRenameTemplateToken,
} from '../../../types/filemanager';
import { isAbortError } from '../../../api/client';
import { fileManagerApi } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { DEFAULT_TEMPLATE_TOKENS } from './renameTemplateHelpers';

export type BatchRenameMode = 'template' | 'replace' | 'episode' | 'affix' | 'sequence';

export interface BatchRenameRuleState {
  mode: BatchRenameMode;
  find: string;
  replace: string;
  useRegex: boolean;
  caseSensitive: boolean;
  includeExt: boolean;
  prefix: string;
  suffix: string;
  trimStart: number;
  trimEnd: number;
  title: string;
  season: string;
  epOffset: number;
  epPad: number;
  keepTags: boolean;
  episodeTpl: string;
  startNum: number;
  step: number;
  seqTpl: string;
  templateTokens: FmRenameTemplateToken[];
  fieldOverrides: Record<string, string>;
}

export type SetBatchRenameRuleField = <K extends keyof BatchRenameRuleState>(
  field: K,
  value: BatchRenameRuleState[K]
) => void;

interface BatchRenameState {
  rule: BatchRenameRuleState;
  rows: FmBatchRenamePreviewRow[];
  loading: boolean;
  previewErr: string;
  executing: boolean;
}

type SetRuleFieldAction = {
  [K in keyof BatchRenameRuleState]: {
    type: 'SET_RULE_FIELD';
    field: K;
    value: BatchRenameRuleState[K];
  };
}[keyof BatchRenameRuleState];

type BatchRenameAction =
  | SetRuleFieldAction
  | { type: 'PREVIEW_START' }
  | { type: 'PREVIEW_SUCCESS'; rows: FmBatchRenamePreviewRow[] }
  | { type: 'PREVIEW_ERROR'; error: string }
  | { type: 'EXECUTE_START' }
  | { type: 'EXECUTE_END' };

const initialBatchRenameState: BatchRenameState = {
  rule: {
    mode: 'episode',
    find: '',
    replace: '',
    useRegex: false,
    caseSensitive: false,
    includeExt: false,
    prefix: '',
    suffix: '',
    trimStart: 0,
    trimEnd: 0,
    title: '',
    season: '1',
    epOffset: 0,
    epPad: 2,
    keepTags: true,
    episodeTpl: '{title} S{season}E{ep}{tags}{ext}',
    startNum: 1,
    step: 1,
    seqTpl: '{title} {num}{ext}',
    templateTokens: DEFAULT_TEMPLATE_TOKENS,
    fieldOverrides: {},
  },
  rows: [],
  loading: false,
  previewErr: '',
  executing: false,
};

function isBatchRenameRuleDirty(rule: BatchRenameRuleState): boolean {
  const defaults = initialBatchRenameState.rule;
  if (
    rule.mode !== defaults.mode ||
    rule.find !== defaults.find ||
    rule.replace !== defaults.replace ||
    rule.useRegex !== defaults.useRegex ||
    rule.caseSensitive !== defaults.caseSensitive ||
    rule.includeExt !== defaults.includeExt ||
    rule.prefix !== defaults.prefix ||
    rule.suffix !== defaults.suffix ||
    rule.trimStart !== defaults.trimStart ||
    rule.trimEnd !== defaults.trimEnd ||
    rule.title !== defaults.title ||
    rule.season !== defaults.season ||
    rule.epOffset !== defaults.epOffset ||
    rule.epPad !== defaults.epPad ||
    rule.keepTags !== defaults.keepTags ||
    rule.episodeTpl !== defaults.episodeTpl ||
    rule.startNum !== defaults.startNum ||
    rule.step !== defaults.step ||
    rule.seqTpl !== defaults.seqTpl
  ) {
    return true;
  }
  if (Object.values(rule.fieldOverrides).some((value) => value !== '')) {
    return true;
  }
  return JSON.stringify(rule.templateTokens) !== JSON.stringify(defaults.templateTokens);
}

function batchRenameReducer(state: BatchRenameState, action: BatchRenameAction): BatchRenameState {
  switch (action.type) {
    case 'SET_RULE_FIELD':
      return {
        ...state,
        rule: {
          ...state.rule,
          [action.field]: action.value,
        },
        loading: true,
        previewErr: '',
      };
    case 'PREVIEW_START':
      return { ...state, loading: true, previewErr: '' };
    case 'PREVIEW_SUCCESS':
      return { ...state, rows: action.rows, loading: false };
    case 'PREVIEW_ERROR':
      return { ...state, previewErr: action.error, loading: false };
    case 'EXECUTE_START':
      return { ...state, executing: true };
    case 'EXECUTE_END':
      return { ...state, executing: false };
  }
}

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

export function useBatchRename({
  medium,
  driveId,
  items,
  onClose,
  onDone,
}: {
  medium: string;
  driveId: string;
  items: FmEntry[];
  onClose: () => void;
  onDone: () => void;
}) {
  const [state, dispatch] = useReducer(batchRenameReducer, initialBatchRenameState);
  const { rule: ruleState, rows, loading, previewErr, executing } = state;

  const setRuleField = <K extends keyof BatchRenameRuleState>(
    field: K,
    value: BatchRenameRuleState[K]
  ) => {
    dispatch({ type: 'SET_RULE_FIELD', field, value } as SetRuleFieldAction);
  };

  const rule: FmBatchRenameRule = useMemo(() => {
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
  }, [ruleState]);

  useEffect(() => {
    const controller = new AbortController();
    dispatch({ type: 'PREVIEW_START' });
    const timer = setTimeout(async () => {
      if (controller.signal.aborted) return;
      try {
        const res = await fileManagerApi.fmBatchRenamePreview(
          {
            medium,
            drive_id: driveId,
            items: items.map((it) => ({
              id: it.id,
              name: it.name,
              is_dir: it.is_dir,
              parent_id: it.parent_id,
            })),
            rule,
          },
          { signal: controller.signal }
        );
        if (!controller.signal.aborted) {
          dispatch({ type: 'PREVIEW_SUCCESS', rows: res });
        }
      } catch (e: unknown) {
        if (!controller.signal.aborted && !isAbortError(e)) {
          dispatch({ type: 'PREVIEW_ERROR', error: getErrorMessage(e, '预览失败') });
        }
      }
    }, 180);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  }, [medium, driveId, items, rule]);

  const conflictCount = rows.filter((r) => Boolean(r.conflict)).length;
  const changedCount = rows.filter((r) => r.changed).length;
  const isDirty = useMemo(() => isBatchRenameRuleDirty(ruleState), [ruleState]);

  const handleExecute = async () => {
    if (executing || loading || Boolean(previewErr) || conflictCount > 0 || changedCount === 0) {
      return;
    }
    dispatch({ type: 'EXECUTE_START' });
    try {
      const res = await fileManagerApi.fmBatchRenameExecute({
        medium,
        drive_id: driveId,
        items: rows,
      });
      if (res.failed > 0) {
        notify(
          'error',
          `重命名完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`
        );
      } else {
        notify('success', `已批量重命名 ${res.succeeded} 个项目`);
      }
      onDone();
      onClose();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '批量重命名失败'));
    } finally {
      dispatch({ type: 'EXECUTE_END' });
    }
  };

  return {
    ruleState,
    rows,
    loading,
    previewErr,
    executing,
    isDirty,
    conflictCount,
    changedCount,
    setRuleField,
    handleExecute,
  };
}
