import { Plus, Trash2 } from 'lucide-react';
import type { PathRule } from '../../../types/common';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../../ui/styles';

export interface PathRulesEditorProps {
  rules: PathRule[];
  onChange: (next: PathRule[]) => void;
  fromPlaceholder?: string;
  toPlaceholder?: string;
}

export function PathRulesEditor({
  rules,
  onChange,
  fromPlaceholder = '源路径前缀',
  toPlaceholder = '目标路径前缀',
}: PathRulesEditorProps) {
  return (
    <div className="space-y-1.5">
      {rules.map((r, idx) => (
        <div
          key={idx}
          className="grid grid-cols-1 sm:grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2"
        >
          <input
            value={r.from_prefix}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], from_prefix: e.target.value };
              onChange(next);
            }}
            placeholder={fromPlaceholder}
            aria-label={`${fromPlaceholder} ${idx + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <span
            className="hidden sm:inline text-xs text-ink-muted font-mono text-center"
            aria-hidden="true"
          >
            →
          </span>
          <input
            value={r.to_prefix}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], to_prefix: e.target.value };
              onChange(next);
            }}
            placeholder={toPlaceholder}
            aria-label={`${toPlaceholder} ${idx + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${idx + 1} 条前缀映射`}
            title="删除前缀映射"
            onClick={() => onChange(rules.filter((_, i) => i !== idx))}
            className={`${btnDangerCls} max-sm:justify-self-end`}
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => onChange([...rules, { from_prefix: '', to_prefix: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加前缀映射
      </button>
    </div>
  );
}
