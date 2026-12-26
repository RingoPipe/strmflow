import { useId, useMemo, useState } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../../ui/styles';
import {
  addHeaderEntry,
  removeHeaderEntry,
  setHeaderValue,
  tryRenameHeaderKey,
} from './headersHelpers';
import { validateHeaderEntries } from './ruleValidation';

export interface HeadersEditorProps {
  headers: Record<string, string>;
  onChange: (next: Record<string, string>) => void;
}

const invalidInputCls = `${inputCls} border-border-danger focus:border-ink-danger font-mono lg:text-xs`;
const validInputCls = `${inputCls} font-mono lg:text-xs`;

export function HeadersEditor({ headers, onChange }: HeadersEditorProps) {
  const idPrefix = useId();
  const [draftState, setDraftState] = useState<{
    sourceHeaders: Record<string, string> | undefined;
    drafts: Record<number, string>;
  }>({ sourceHeaders: headers, drafts: {} });

  const activeDrafts = useMemo(
    () => (draftState.sourceHeaders === headers ? draftState.drafts : {}),
    [draftState, headers]
  );

  const entries = useMemo(() => Object.entries(headers ?? {}), [headers]);
  const validations = useMemo(() => validateHeaderEntries(entries), [entries]);

  const clearDraft = (index: number) => {
    if (!Object.prototype.hasOwnProperty.call(activeDrafts, index)) return;
    const nextDrafts = { ...activeDrafts };
    delete nextDrafts[index];
    setDraftState({ sourceHeaders: headers, drafts: nextDrafts });
  };

  return (
    <div className="space-y-1.5">
      {entries.map(([k, v], i) => {
        const validation = validations[i] ?? {};
        const hasDraft = Object.prototype.hasOwnProperty.call(activeDrafts, i);
        const displayedKey = hasDraft ? activeDrafts[i] : k;
        const collisionMessage = hasDraft
          ? displayedKey.trim()
            ? `请求头名称 "${displayedKey}" 已存在，无法重复命名`
            : '请求头名称不能为空'
          : undefined;
        const keyError = collisionMessage ?? validation.keyError;
        const valueError = validation.valueError;
        const keyErrId = keyError ? `${idPrefix}-key-err-${i}` : undefined;
        const valErrId = valueError ? `${idPrefix}-val-err-${i}` : undefined;

        return (
          <div key={i} className="space-y-1">
            <div className="grid grid-cols-1 sm:grid-cols-[1fr_1.5fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2">
              <input
                value={displayedKey}
                onChange={(e) => {
                  const nextKey = e.target.value;
                  if (nextKey === k) {
                    clearDraft(i);
                    return;
                  }
                  const res = tryRenameHeaderKey(headers, k, nextKey, v);
                  if (res.collision) {
                    setDraftState({
                      sourceHeaders: headers,
                      drafts: { ...activeDrafts, [i]: nextKey },
                    });
                    return;
                  }
                  clearDraft(i);
                  onChange(res.headers);
                }}
                onBlur={() => clearDraft(i)}
                placeholder="Header 名称"
                aria-label={`Header 名称 ${i + 1}`}
                aria-invalid={keyError ? true : undefined}
                aria-describedby={keyErrId}
                className={keyError ? invalidInputCls : validInputCls}
              />
              <input
                value={v ?? ''}
                onChange={(e) => {
                  onChange(setHeaderValue(headers, k, e.target.value));
                }}
                placeholder="Header 值"
                aria-label={`Header 值 ${i + 1}`}
                aria-invalid={valueError ? true : undefined}
                aria-describedby={valErrId}
                className={valueError ? invalidInputCls : validInputCls}
              />
              <button
                type="button"
                aria-label={`删除第 ${i + 1} 条请求头`}
                title="删除请求头"
                onClick={() => {
                  onChange(removeHeaderEntry(headers, k));
                }}
                className={`${btnDangerCls} max-sm:justify-self-end`}
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
            {keyError && (
              <p id={keyErrId} role="alert" className="text-[11px] text-ink-danger leading-snug">
                {keyError}
              </p>
            )}
            {valueError && (
              <p id={valErrId} role="alert" className="text-[11px] text-ink-danger leading-snug">
                {valueError}
              </p>
            )}
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => {
          onChange(addHeaderEntry(headers));
        }}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加请求头
      </button>
    </div>
  );
}
