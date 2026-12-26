import { useId, useMemo } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import type { RegexMappingRule } from '../../../types/common';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../../ui/styles';
import { RegexRulesTester } from './RegexRulesTester';
import { validateRegexRules } from './ruleValidation';

export interface RegexRulesEditorProps {
  rules: RegexMappingRule[];
  onChange: (next: RegexMappingRule[]) => void;
  sharedRules?: RegexMappingRule[];
  showTester?: boolean;
}

const invalidInputCls = `${inputCls} border-border-danger focus:border-ink-danger font-mono lg:text-xs`;
const validInputCls = `${inputCls} font-mono lg:text-xs`;

export function RegexRulesEditor({
  rules,
  onChange,
  sharedRules = [],
  showTester = true,
}: RegexRulesEditorProps) {
  const idPrefix = useId();
  const safeRules = useMemo(() => (Array.isArray(rules) ? rules : []), [rules]);
  const safeSharedRules = useMemo(
    () => (Array.isArray(sharedRules) ? sharedRules : []),
    [sharedRules]
  );
  const validations = useMemo(() => validateRegexRules(safeRules), [safeRules]);

  return (
    <div className="space-y-2">
      {safeRules.map((r, idx) => {
        const regexError = validations[idx]?.regexError;
        const errId = regexError ? `${idPrefix}-regex-err-${idx}` : undefined;

        return (
          <div key={idx} className="space-y-1">
            <div className="grid grid-cols-1 sm:grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2">
              <input
                value={r?.regex ?? ''}
                onChange={(e) => {
                  const next = [...safeRules];
                  next[idx] = {
                    regex: e.target.value,
                    replacement: r?.replacement ?? '',
                  };
                  onChange(next);
                }}
                placeholder="正则表达式 (如 ^/my-drive/(.*)$)"
                aria-label={`正则表达式 ${idx + 1}`}
                aria-invalid={regexError ? true : undefined}
                aria-describedby={errId}
                className={regexError ? invalidInputCls : validInputCls}
              />
              <span
                className="hidden sm:inline text-xs text-ink-muted font-mono text-center"
                aria-hidden="true"
              >
                ⇒
              </span>
              <input
                value={r?.replacement ?? ''}
                onChange={(e) => {
                  const next = [...safeRules];
                  next[idx] = {
                    regex: r?.regex ?? '',
                    replacement: e.target.value,
                  };
                  onChange(next);
                }}
                placeholder="替换值 (如 /gd2/$1)"
                aria-label={`替换值 ${idx + 1}`}
                className={validInputCls}
              />
              <button
                type="button"
                aria-label={`删除第 ${idx + 1} 条正则规则`}
                title="删除正则规则"
                onClick={() => onChange(safeRules.filter((_, i) => i !== idx))}
                className={`${btnDangerCls} max-sm:justify-self-end`}
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
            {regexError && (
              <p id={errId} role="alert" className="text-[11px] text-ink-danger leading-snug">
                {regexError}
              </p>
            )}
          </div>
        );
      })}

      <button
        type="button"
        onClick={() => onChange([...safeRules, { regex: '', replacement: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加正则规则
      </button>

      {showTester && <RegexRulesTester rules={safeRules} sharedRules={safeSharedRules} />}
    </div>
  );
}
