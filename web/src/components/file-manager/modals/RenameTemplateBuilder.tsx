import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  FileCode2,
  GripVertical,
  Plus,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import type { FmRenameTemplateToken } from '../../../types';
import { FieldInput, FormField, inputCls } from '../../UiPrimitives';
import {
  RENAME_TEMPLATE_FIELDS,
  RENAME_TEMPLATE_PRESETS,
  type RenameFieldMeta,
} from './renameTemplateHelpers';

const FIELD_META_MAP = new Map(RENAME_TEMPLATE_FIELDS.map((f) => [f.key, f]));

const QUICK_SEPARATORS: Array<{ value: string; display: string; title: string }> = [
  { value: ' - ', display: '␣-␣', title: '空格-空格' },
  { value: '.', display: '.', title: '点号' },
  { value: ' ', display: '␣', title: '空格' },
  { value: ' (', display: '␣(', title: '空格左括号' },
  { value: ')', display: ')', title: '右括号' },
  { value: '[', display: '[', title: '左方括号' },
  { value: ']', display: ']', title: '右方括号' },
  { value: '-', display: '-', title: '连字符' },
];

function visualizeSpaces(raw: string): string {
  return raw.replace(/ /g, '␣');
}

export function RenameTemplateBuilder({
  tokens,
  fieldOverrides,
  epOffset,
  epPad,
  onChangeTokens,
  onChangeOverrides,
  onChangeEpOffset,
  onChangeEpPad,
}: {
  tokens: FmRenameTemplateToken[];
  fieldOverrides: Record<string, string>;
  epOffset: number;
  epPad: number;
  onChangeTokens: (next: FmRenameTemplateToken[]) => void;
  onChangeOverrides: (next: Record<string, string>) => void;
  onChangeEpOffset: (next: number) => void;
  onChangeEpPad: (next: number) => void;
}) {
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const menuContainerRef = useRef<HTMLDivElement | null>(null);
  const menuTriggerRef = useRef<HTMLButtonElement | null>(null);
  const chipRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const pendingFocusRef = useRef<{ type: 'chip'; index: number } | { type: 'trigger' } | null>(
    null
  );

  useEffect(() => {
    if (!menuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (menuContainerRef.current && !menuContainerRef.current.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        setMenuOpen(false);
        menuTriggerRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', handlePointerDown);
    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      window.removeEventListener('keydown', handleKeyDown, true);
    };
  }, [menuOpen]);

  useEffect(() => {
    const pending = pendingFocusRef.current;
    if (!pending) return;
    pendingFocusRef.current = null;
    if (pending.type === 'chip') {
      chipRefs.current[pending.index]?.focus();
    } else {
      menuTriggerRef.current?.focus();
    }
  }, [tokens]);

  const activeFields = useMemo(() => {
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
  }, [tokens]);

  const hasEpisodeOrIndex = useMemo(
    () =>
      tokens.some(
        (t) =>
          t.kind === 'field' &&
          (t.value === 'season_episode' || t.value === 'episode' || t.value === 'index')
      ),
    [tokens]
  );

  const hasAnyOverride = useMemo(
    () => Object.values(fieldOverrides).some((v) => v.trim().length > 0),
    [fieldOverrides]
  );

  const safeSelectedIdx =
    selectedIdx !== null && selectedIdx >= 0 && selectedIdx < tokens.length ? selectedIdx : null;
  const selectedToken = safeSelectedIdx !== null ? tokens[safeSelectedIdx] : null;

  const insertToken = (tok: FmRenameTemplateToken) => {
    const extIdx = tokens.findIndex((t) => t.kind === 'field' && t.value === 'ext');
    const insertAt =
      tok.kind === 'field' && tok.value === 'ext'
        ? tokens.length
        : extIdx >= 0
          ? extIdx
          : tokens.length;
    const next = [...tokens.slice(0, insertAt), tok, ...tokens.slice(insertAt)];
    onChangeTokens(next);
    setSelectedIdx(insertAt);
  };

  const updateToken = (idx: number, patch: Partial<FmRenameTemplateToken>) => {
    const next = tokens.map((t, i) => (i === idx ? { ...t, ...patch } : t));
    onChangeTokens(next);
  };

  const removeToken = (idx: number) => {
    const next = tokens.filter((_, i) => i !== idx);
    pendingFocusRef.current =
      next.length > 0
        ? { type: 'chip', index: Math.min(idx, next.length - 1) }
        : { type: 'trigger' };
    onChangeTokens(next);
    setSelectedIdx(null);
  };

  const moveToken = (from: number, to: number) => {
    if (
      !Number.isInteger(from) ||
      !Number.isInteger(to) ||
      from < 0 ||
      from >= tokens.length ||
      to < 0 ||
      to >= tokens.length ||
      from === to
    ) {
      return;
    }
    const next = [...tokens];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    pendingFocusRef.current = { type: 'chip', index: to };
    onChangeTokens(next);
    setSelectedIdx(to);
  };

  const setOverride = (key: string, val: string) => {
    onChangeOverrides({ ...fieldOverrides, [key]: val });
  };

  return (
    <div className="space-y-3 rounded-lg bg-surface-subtle/60 border border-slate-200/80 dark:border-zinc-800 p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="text-[11px] font-medium text-ink-muted mr-1">快捷预设:</span>
          {RENAME_TEMPLATE_PRESETS.map((preset) => (
            <button
              key={preset.id}
              type="button"
              onClick={() => {
                onChangeTokens(preset.tokens.map((t) => ({ ...t })));
                setSelectedIdx(null);
              }}
              className="inline-flex items-center justify-center rounded-md border border-border-default bg-surface-elevated px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
            >
              {preset.label}
            </button>
          ))}
        </div>
        <span className="text-[11px] text-ink-muted">
          实线=必填 · 虚线=空值时自动省略连接符 · 可拖拽或点击调整
        </span>
      </div>

      <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle p-2.5 space-y-2.5">
        <div className="flex flex-wrap items-center gap-1.5 min-h-[36px]">
          <span className="inline-flex items-center gap-1 text-xs font-medium text-ink-muted pr-1.5 select-none">
            <FileCode2 className="h-3.5 w-3.5 text-ink-success" />
            文件名
          </span>

          {tokens.map((tok, idx) => {
            const isSelected = safeSelectedIdx === idx;
            const fieldMeta = tok.kind === 'field' ? FIELD_META_MAP.get(tok.value) : null;
            const isOptional = tok.kind === 'field' && Boolean(tok.optional);

            const chipAriaLabel =
              tok.kind === 'text'
                ? `固定分隔符：${tok.value === ' ' ? '空格' : tok.value}`
                : undefined;

            return (
              <button
                key={`${tok.kind}-${tok.value}-${idx}`}
                ref={(el) => {
                  chipRefs.current[idx] = el;
                }}
                type="button"
                draggable
                onDragStart={(e) => {
                  e.dataTransfer?.setData('text/plain', String(idx));
                  setDragIdx(idx);
                }}
                onDragOver={(e) => e.preventDefault()}
                onDrop={(e) => {
                  e.preventDefault();
                  const raw = e.dataTransfer?.getData('text/plain')?.trim();
                  const parsed = raw ? Number(raw) : Number.NaN;
                  const fromIdx = dragIdx ?? (Number.isInteger(parsed) ? parsed : null);
                  if (
                    fromIdx !== null &&
                    fromIdx >= 0 &&
                    fromIdx < tokens.length &&
                    fromIdx !== idx
                  ) {
                    moveToken(fromIdx, idx);
                  }
                  setDragIdx(null);
                }}
                onDragEnd={() => setDragIdx(null)}
                onClick={() => setSelectedIdx(isSelected ? null : idx)}
                aria-pressed={isSelected}
                aria-label={chipAriaLabel}
                className={`relative group inline-flex items-center justify-center gap-1 rounded-md px-2 py-1 text-xs font-medium transition-all cursor-grab active:cursor-grabbing max-lg:min-h-[44px] max-lg:min-w-[44px] ${
                  tok.kind === 'text'
                    ? 'border border-slate-300/90 dark:border-zinc-700 bg-slate-100/90 dark:bg-zinc-800/90 font-mono text-slate-700 dark:text-zinc-300'
                    : isOptional
                      ? 'border border-dashed border-border-strong bg-surface-subtle text-ink-secondary'
                      : 'border border-border-strong bg-surface-subtle text-ink-primary'
                } ${
                  isSelected
                    ? 'ring-2 ring-emerald-500/50 ring-offset-1 ring-offset-surface-subtle'
                    : 'hover:border-border-strong'
                }`}
              >
                <GripVertical
                  className="h-3 w-3 opacity-40 group-hover:opacity-80 shrink-0"
                  aria-hidden="true"
                />
                {tok.kind === 'text' ? (
                  <span>{visualizeSpaces(tok.value || ' ')}</span>
                ) : (
                  <span className="inline-flex items-center gap-1">
                    <span className="sr-only">变量积木：</span>
                    {tok.prefix && (
                      <>
                        <span className="font-mono text-[11px] opacity-65">
                          {visualizeSpaces(tok.prefix)}
                        </span>{' '}
                      </>
                    )}
                    <span>{fieldMeta?.label ?? tok.value}</span>
                    {tok.suffix && (
                      <>
                        {' '}
                        <span className="font-mono text-[11px] opacity-65">
                          {visualizeSpaces(tok.suffix)}
                        </span>
                      </>
                    )}
                    <span className="sr-only">{isOptional ? '（可选）' : '（必填）'}</span>
                  </span>
                )}
              </button>
            );
          })}
        </div>

        <div className="flex flex-wrap items-center gap-1.5 pt-2 border-t border-slate-200/70 dark:border-zinc-800/80">
          <div ref={menuContainerRef} className="relative">
            <button
              ref={menuTriggerRef}
              type="button"
              onClick={() => setMenuOpen((prev) => !prev)}
              aria-expanded={menuOpen}
              className="inline-flex items-center justify-center gap-1 rounded-md border border-border-default bg-surface-elevated px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
            >
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              插入变量
              <ChevronDown className="h-3 w-3 opacity-70" aria-hidden="true" />
            </button>
            {menuOpen && (
              <div className="absolute left-0 top-full mt-1.5 z-30 w-[min(16rem,calc(100vw-2rem))] rounded-lg border border-border-default bg-surface-elevated p-1.5 shadow-lg grid grid-cols-2 gap-1">
                {RENAME_TEMPLATE_FIELDS.map((field) => (
                  <button
                    key={field.key}
                    type="button"
                    onClick={() => {
                      insertToken({
                        kind: 'field',
                        value: field.key,
                        prefix: field.defaultPrefix ?? '',
                        suffix: field.defaultSuffix ?? '',
                        optional: Boolean(field.defaultOptional),
                      });
                      setMenuOpen(false);
                    }}
                    className="flex items-center justify-between rounded-md px-2 py-1.5 text-left text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
                  >
                    <span>{field.label}</span>
                    {field.defaultOptional && (
                      <span className="text-[10px] text-ink-muted">可选</span>
                    )}
                  </button>
                ))}
              </div>
            )}
          </div>

          <span className="h-4 w-px bg-slate-200 dark:bg-zinc-700 mx-0.5" aria-hidden="true" />

          {QUICK_SEPARATORS.map((sep) => (
            <button
              key={sep.value}
              type="button"
              title={`插入分隔符：${sep.title}`}
              aria-label={`插入分隔符：${sep.title}`}
              onClick={() => insertToken({ kind: 'text', value: sep.value })}
              className="inline-flex items-center justify-center rounded-md border border-border-default bg-surface-subtle px-2 py-1 font-mono text-xs text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
            >
              {sep.display}
            </button>
          ))}
        </div>

        {selectedToken && safeSelectedIdx !== null && (
          <div className="flex flex-wrap items-center gap-2 rounded-md border border-border-default bg-surface-subtle px-2.5 py-2 text-xs">
            <span className="font-medium text-ink-primary">
              调整积木：
              {selectedToken.kind === 'text'
                ? '固定分隔符'
                : (FIELD_META_MAP.get(selectedToken.value)?.label ?? selectedToken.value)}
            </span>

            {selectedToken.kind === 'text' ? (
              <input
                type="text"
                aria-label="固定文本内容"
                value={selectedToken.value}
                onChange={(e) => updateToken(safeSelectedIdx, { value: e.target.value })}
                className="w-28 rounded border border-slate-300 dark:border-zinc-700 bg-surface-subtle px-2 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
              />
            ) : (
              <>
                <label className="inline-flex items-center gap-1 text-ink-muted">
                  <span>前缀</span>
                  <input
                    type="text"
                    aria-label="积木前缀连接符"
                    value={selectedToken.prefix ?? ''}
                    onChange={(e) => updateToken(safeSelectedIdx, { prefix: e.target.value })}
                    placeholder="如 . 或 空格"
                    className="w-20 rounded border border-slate-300 dark:border-zinc-700 bg-surface-subtle px-1.5 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
                  />
                </label>
                <label className="inline-flex items-center gap-1 text-ink-muted">
                  <span>后缀</span>
                  <input
                    type="text"
                    aria-label="积木后缀连接符"
                    value={selectedToken.suffix ?? ''}
                    onChange={(e) => updateToken(safeSelectedIdx, { suffix: e.target.value })}
                    placeholder="如 ) 或 ]"
                    className="w-20 rounded border border-slate-300 dark:border-zinc-700 bg-surface-subtle px-1.5 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
                  />
                </label>
                <label className="inline-flex items-center gap-1.5 text-slate-700 dark:text-zinc-200 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={Boolean(selectedToken.optional)}
                    onChange={(e) => updateToken(safeSelectedIdx, { optional: e.target.checked })}
                    className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
                  />
                  空值自动省略（虚线）
                </label>
              </>
            )}

            <div className="ml-auto flex items-center gap-1">
              <button
                type="button"
                aria-label="向左移动积木"
                disabled={safeSelectedIdx === 0}
                onClick={() => moveToken(safeSelectedIdx, safeSelectedIdx - 1)}
                className="inline-flex items-center justify-center rounded border border-border-default bg-surface-subtle p-1 text-ink-secondary disabled:opacity-40 hover:border-border-strong hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
              >
                <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                aria-label="向右移动积木"
                disabled={safeSelectedIdx === tokens.length - 1}
                onClick={() => moveToken(safeSelectedIdx, safeSelectedIdx + 1)}
                className="inline-flex items-center justify-center rounded border border-border-default bg-surface-subtle p-1 text-ink-secondary disabled:opacity-40 hover:border-border-strong hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
              >
                <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                aria-label="删除积木"
                onClick={() => removeToken(safeSelectedIdx)}
                className="inline-flex items-center justify-center rounded border border-rose-200 dark:border-rose-500/30 bg-rose-50/70 dark:bg-rose-500/10 p-1 text-rose-600 dark:text-rose-300 hover:bg-rose-500/20 max-lg:min-h-[44px] max-lg:min-w-[44px]"
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>
        )}
      </div>

      <div className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="text-xs font-medium text-slate-700 dark:text-zinc-200">
            变量参数补充 / 覆盖
            <span className="ml-2 font-normal text-[11px] text-ink-muted">
              留空 = 自动识别原文件名；填写后统一补充或覆盖本批文件
            </span>
          </div>
          {hasAnyOverride && (
            <button
              type="button"
              onClick={() => onChangeOverrides({})}
              className="inline-flex items-center justify-center gap-1 text-xs text-ink-muted hover:text-slate-800 dark:hover:text-zinc-100 max-lg:min-h-[44px] max-lg:min-w-[44px]"
            >
              <RotateCcw className="h-3 w-3" aria-hidden="true" />
              清空手动值
            </button>
          )}
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
          {activeFields.map((field) => (
            <FormField key={field.key} label={field.label}>
              <FieldInput
                value={fieldOverrides[field.key] ?? ''}
                onChange={(e) => setOverride(field.key, e.target.value)}
                placeholder={field.placeholder}
                className={inputCls}
              />
            </FormField>
          ))}

          {hasEpisodeOrIndex && (
            <div className="grid grid-cols-2 gap-2">
              <FormField label="集数偏移">
                <FieldInput
                  type="number"
                  value={epOffset}
                  onChange={(e) => onChangeEpOffset(Number(e.target.value))}
                  className={inputCls}
                />
              </FormField>
              <FormField label="补零位数">
                <FieldInput
                  type="number"
                  min={1}
                  max={4}
                  value={epPad}
                  onChange={(e) => onChangeEpPad(Number(e.target.value))}
                  className={inputCls}
                />
              </FormField>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
