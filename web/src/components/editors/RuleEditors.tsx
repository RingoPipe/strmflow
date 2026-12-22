import { useState } from 'react';
import { Play, Plus, Trash2 } from 'lucide-react';
import type { PathRule, RegexMappingRule } from '../../types';
import { integrationsApi } from '../../api/integrations';
import { getErrorMessage } from '../../utils/error';
import { AlertBanner } from '../ui/AlertBanner';
import { LiveStatus } from '../ui/Status';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../ui/styles';

export function PathRulesEditor({
  rules,
  onChange,
  fromPlaceholder = '源路径前缀',
  toPlaceholder = '目标路径前缀',
}: {
  rules: PathRule[];
  onChange: (next: PathRule[]) => void;
  fromPlaceholder?: string;
  toPlaceholder?: string;
}) {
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
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => onChange([...rules, { from_prefix: '', to_prefix: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" /> 添加前缀映射
      </button>
    </div>
  );
}

export function RegexRulesEditor({
  rules,
  onChange,
  sharedRules = [],
  showTester = true,
}: {
  rules: RegexMappingRule[];
  onChange: (next: RegexMappingRule[]) => void;
  sharedRules?: RegexMappingRule[];
  showTester?: boolean;
}) {
  const [samplePath, setSamplePath] = useState('/my-drive/动漫/S01E01.mkv');
  const [previewOut, setPreviewOut] = useState<{ output_path: string; matched: boolean } | null>(
    null
  );
  const [previewErr, setPreviewErr] = useState('');

  const runPreview = async () => {
    setPreviewErr('');
    try {
      const res = await integrationsApi.previewRegexRules({
        sample_path: samplePath,
        shared_rules: sharedRules,
        rules,
      });
      setPreviewOut(res);
    } catch (e: unknown) {
      setPreviewErr(getErrorMessage(e));
    }
  };

  return (
    <div className="space-y-2">
      {rules.map((r, idx) => (
        <div
          key={idx}
          className="grid grid-cols-1 sm:grid-cols-[1fr_auto_1fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2"
        >
          <input
            value={r.regex}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], regex: e.target.value };
              onChange(next);
            }}
            placeholder="正则表达式 (如 ^/my-drive/(.*)$)"
            aria-label={`正则表达式 ${idx + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <span
            className="hidden sm:inline text-xs text-ink-muted font-mono text-center"
            aria-hidden="true"
          >
            ⇒
          </span>
          <input
            value={r.replacement}
            onChange={(e) => {
              const next = [...rules];
              next[idx] = { ...next[idx], replacement: e.target.value };
              onChange(next);
            }}
            placeholder="替换值 (如 /gd2/$1)"
            aria-label={`替换值 ${idx + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${idx + 1} 条正则规则`}
            title="删除正则规则"
            onClick={() => onChange(rules.filter((_, i) => i !== idx))}
            className={`${btnDangerCls} max-sm:justify-self-end`}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}

      <button
        type="button"
        onClick={() => onChange([...rules, { regex: '', replacement: '' }])}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" /> 添加正则规则
      </button>

      {showTester && (
        <div className="relative rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-surface-canvas/60 p-2.5 space-y-1.5 max-w-2xl">
          <div className="flex flex-col sm:flex-row gap-1.5">
            <input
              value={samplePath}
              onChange={(e) => setSamplePath(e.target.value)}
              placeholder="输入测试路径..."
              aria-label="测试路径"
              className={`${inputCls} font-mono lg:text-xs flex-1`}
            />
            <button type="button" onClick={runPreview} className={btnSecondaryCls}>
              <Play className="h-3.5 w-3.5" /> 测试匹配
            </button>
          </div>
          {previewErr && (
            <AlertBanner variant="danger" compact>
              {previewErr}
            </AlertBanner>
          )}
          <LiveStatus
            className={previewOut ? 'text-xs font-mono flex items-center gap-2' : 'sr-only'}
          >
            {previewOut && (
              <>
                <span
                  className={
                    previewOut.matched
                      ? 'text-emerald-700 dark:text-emerald-400'
                      : 'text-amber-700 dark:text-amber-400'
                  }
                >
                  [{previewOut.matched ? '命中' : '未命中'}]
                </span>
                <span className="truncate">{previewOut.output_path}</span>
              </>
            )}
          </LiveStatus>
        </div>
      )}
    </div>
  );
}

export function HeadersEditor({
  headers,
  onChange,
}: {
  headers: Record<string, string>;
  onChange: (next: Record<string, string>) => void;
}) {
  const entries = Object.entries(headers || {});

  const updateKey = (oldKey: string, newKey: string, val: string) => {
    const next: Record<string, string> = {};
    for (const [k, v] of entries) {
      next[k === oldKey ? newKey : k] = k === oldKey ? val : v;
    }
    onChange(next);
  };

  const addHeader = () => {
    let idx = entries.length + 1;
    let key = `X-Header-${idx}`;
    while (key in (headers || {})) {
      idx++;
      key = `X-Header-${idx}`;
    }
    onChange({ ...(headers || {}), [key]: '' });
  };

  return (
    <div className="space-y-1.5">
      {entries.map(([k, v], i) => (
        <div
          key={i}
          className="grid grid-cols-1 sm:grid-cols-[1fr_1.5fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2"
        >
          <input
            value={k}
            onChange={(e) => updateKey(k, e.target.value, v)}
            placeholder="Header 名称"
            aria-label={`Header 名称 ${i + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <input
            value={v}
            onChange={(e) => onChange({ ...headers, [k]: e.target.value })}
            placeholder="Header 值"
            aria-label={`Header 值 ${i + 1}`}
            className={`${inputCls} font-mono lg:text-xs`}
          />
          <button
            type="button"
            aria-label={`删除第 ${i + 1} 条请求头`}
            title="删除请求头"
            onClick={() => {
              const next = { ...headers };
              delete next[k];
              onChange(next);
            }}
            className={`${btnDangerCls} max-sm:justify-self-end`}
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
      <button type="button" onClick={addHeader} className={btnSecondaryCls}>
        <Plus className="h-3.5 w-3.5" /> 添加请求头
      </button>
    </div>
  );
}
