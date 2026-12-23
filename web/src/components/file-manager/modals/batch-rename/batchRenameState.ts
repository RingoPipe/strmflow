import type { FmBatchRenamePreviewRow, FmRenameTemplateToken } from '../../../../types/filemanager';
import { DEFAULT_TEMPLATE_TOKENS } from '../renameTemplateHelpers';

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

export interface BatchRenameState {
  rule: BatchRenameRuleState;
  rows: FmBatchRenamePreviewRow[];
  loading: boolean;
  previewErr: string;
  executing: boolean;
}

export type SetRuleFieldAction = {
  [K in keyof BatchRenameRuleState]: {
    type: 'SET_RULE_FIELD';
    field: K;
    value: BatchRenameRuleState[K];
  };
}[keyof BatchRenameRuleState];

export type BatchRenameAction =
  | SetRuleFieldAction
  | { type: 'PREVIEW_START' }
  | { type: 'PREVIEW_SUCCESS'; rows: FmBatchRenamePreviewRow[] }
  | { type: 'PREVIEW_ERROR'; error: string }
  | { type: 'EXECUTE_START' }
  | { type: 'EXECUTE_END' };

export const initialBatchRenameState: BatchRenameState = {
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

export function isBatchRenameRuleDirty(rule: BatchRenameRuleState): boolean {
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

export function batchRenameReducer(
  state: BatchRenameState,
  action: BatchRenameAction
): BatchRenameState {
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
