import { Plus, Trash2 } from 'lucide-react';
import { btnDangerCls, btnSecondaryCls, inputCls } from '../../ui/styles';
import { addHeaderEntry, removeHeaderEntry, renameHeaderKey } from './headersHelpers';

export interface HeadersEditorProps {
  headers: Record<string, string>;
  onChange: (next: Record<string, string>) => void;
}

export function HeadersEditor({ headers, onChange }: HeadersEditorProps) {
  const entries = Object.entries(headers ?? {});

  return (
    <div className="space-y-1.5">
      {entries.map(([k, v], i) => (
        <div
          key={i}
          className="grid grid-cols-1 sm:grid-cols-[1fr_1.5fr_auto] gap-1.5 items-center max-sm:rounded-lg max-sm:border max-sm:border-border-subtle max-sm:bg-surface-subtle/40 max-sm:p-2"
        >
          <input
            value={k}
            onChange={(e) => onChange(renameHeaderKey(headers, k, e.target.value, v))}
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
            onClick={() => onChange(removeHeaderEntry(headers, k))}
            className={`${btnDangerCls} max-sm:justify-self-end`}
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      ))}
      <button
        type="button"
        onClick={() => onChange(addHeaderEntry(headers))}
        className={btnSecondaryCls}
      >
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加请求头
      </button>
    </div>
  );
}
