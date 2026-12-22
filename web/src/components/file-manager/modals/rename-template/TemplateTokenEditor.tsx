import { ChevronLeft, ChevronRight, Trash2 } from 'lucide-react';
import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import { FIELD_META_MAP } from './renameTemplateBuilderHelpers';

export function TemplateTokenEditor({
  token,
  index,
  tokenCount,
  onUpdate,
  onMove,
  onRemove,
}: {
  token: FmRenameTemplateToken;
  index: number;
  tokenCount: number;
  onUpdate: (idx: number, patch: Partial<FmRenameTemplateToken>) => void;
  onMove: (from: number, to: number) => void;
  onRemove: (idx: number) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-md border border-border-default bg-surface-subtle px-2.5 py-2 text-xs">
      <span className="font-medium text-ink-primary">
        调整积木：
        {token.kind === 'text'
          ? '固定分隔符'
          : (FIELD_META_MAP.get(token.value)?.label ?? token.value)}
      </span>

      {token.kind === 'text' ? (
        <input
          type="text"
          aria-label="固定文本内容"
          value={token.value}
          onChange={(e) => onUpdate(index, { value: e.target.value })}
          className="w-28 rounded border border-control-border bg-surface-subtle px-2 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
        />
      ) : (
        <>
          <label className="inline-flex items-center gap-1 text-ink-muted">
            <span>前缀</span>
            <input
              type="text"
              aria-label="积木前缀连接符"
              value={token.prefix ?? ''}
              onChange={(e) => onUpdate(index, { prefix: e.target.value })}
              placeholder="如 . 或 空格"
              className="w-20 rounded border border-control-border bg-surface-subtle px-1.5 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
            />
          </label>
          <label className="inline-flex items-center gap-1 text-ink-muted">
            <span>后缀</span>
            <input
              type="text"
              aria-label="积木后缀连接符"
              value={token.suffix ?? ''}
              onChange={(e) => onUpdate(index, { suffix: e.target.value })}
              placeholder="如 ) 或 ]"
              className="w-20 rounded border border-control-border bg-surface-subtle px-1.5 py-0.5 font-mono text-xs text-slate-800 dark:text-zinc-100"
            />
          </label>
          <label className="inline-flex items-center gap-1.5 text-slate-700 dark:text-zinc-200 cursor-pointer">
            <input
              type="checkbox"
              checked={Boolean(token.optional)}
              onChange={(e) => onUpdate(index, { optional: e.target.checked })}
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
          disabled={index === 0}
          onClick={() => onMove(index, index - 1)}
          className="inline-flex items-center justify-center rounded border border-border-default bg-surface-subtle p-1 text-ink-secondary disabled:opacity-40 hover:border-border-strong hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
        >
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          aria-label="向右移动积木"
          disabled={index === tokenCount - 1}
          onClick={() => onMove(index, index + 1)}
          className="inline-flex items-center justify-center rounded border border-border-default bg-surface-subtle p-1 text-ink-secondary disabled:opacity-40 hover:border-border-strong hover:text-ink-primary max-lg:min-h-[44px] max-lg:min-w-[44px]"
        >
          <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          aria-label="删除积木"
          onClick={() => onRemove(index)}
          className="inline-flex items-center justify-center rounded border border-rose-200 dark:border-rose-500/30 bg-rose-50/70 dark:bg-rose-500/10 p-1 text-rose-600 dark:text-rose-300 hover:bg-rose-500/20 max-lg:min-h-[44px] max-lg:min-w-[44px]"
        >
          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
