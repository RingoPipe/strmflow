import { useId, useMemo } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import type { PathRule } from '../../../types/common';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../../ui/styles';
import { validatePathRules } from './ruleValidation';

export interface PathRulesEditorProps {
  rules: PathRule[];
  onChange: (next: PathRule[]) => void;
  fromPlaceholder?: string;
  toPlaceholder?: string;
}

const invalidInputCls = `${inputCls} border-border-danger focus:border-ink-danger font-mono lg:text-xs`;
const validInputCls = `${inputCls} font-mono lg:text-xs`;

export function PathRulesEditor({
  rules,
  onChange,
  fromPlaceholder = '源路径前缀',
  toPlaceholder = '目标路径前缀',
}: PathRulesEditorProps) {
  const idPrefix = useId();
  const safeRules = useMemo(() => (Array.isArray(rules) ? rules : []), [rules]);
  const validations = useMemo(() => validatePathRules(safeRules), [safeRules]);

  return (
    <div className="space-y-1.5">
      {safeRules.map((r, idx) => {
        const validation = validations[idx] ?? {};
        const fromErrId = validation.fromError ? `${idPrefix}-from-err-${idx}` : undefined;
        const toErrId = validation.toError ? `${idPrefix}-to-err-${idx}` : undefined;

        return (
          <div key={idx} className="space-y-1">
            <div className="grid grid-cols-1 sm:grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2">
              <input
                value={r?.from_prefix ?? ''}
                onChange={(e) => {
                  const next = [...safeRules];
                  next[idx] = {
                    from_prefix: e.target.value,
                    to_prefix: r?.to_prefix ?? '',
                  };
                  onChange(next);
                }}
                placeholder={fromPlaceholder}
                aria-label={`${fromPlaceholder} ${idx + 1}`}
                aria-invalid={validation.fromError ? true : undefined}
                aria-describedby={fromErrId}
                className={validation.fromError ? invalidInputCls : validInputCls}
              />
              <span
                className="hidden sm:inline text-xs text-ink-muted font-mono text-center"
                aria-hidden="true"
              >
                →
              </span>
              <input
                value={r?.to_prefix ?? ''}
                onChange={(e) => {
                  const next = [...safeRules];
                  next[idx] = {
                    from_prefix: r?.from_prefix ?? '',
                    to_prefix: e.target.value,
                  };
                  onChange(next);
                }}
                placeholder={toPlaceholder}
                aria-label={`${toPlaceholder} ${idx + 1}`}
                aria-invalid={validation.toError ? true : undefined}
                aria-describedby={toErrId}
                className={validation.toError ? invalidInputCls : validInputCls}
              />
              <button
                type="button"
                aria-label={`删除第 ${idx + 1} 条前缀映射`}
                title="删除前缀映射"
                onClick={() => onChange(safeRules.filter((_, i) => i !== idx))}
                className={`${btnDangerCls} max-sm:justify-self-end`}
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
            {validation.fromError && (
              <p id={fromErrId} role="alert" className="text-[11px] text-ink-danger leading-snug">
                {validation.fromError}
              </p>
            )}
            {validation.toError && (
              <p id={toErrId} role="alert" className="text-[11px] text-ink-danger leading-snug">
                {validation.toError}
              </p>
            )}
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => onChange([...safeRules, { from_prefix: '', to_prefix: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加前缀映射
      </button>
    </div>
  );
}
