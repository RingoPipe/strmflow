import { Plus, Trash2 } from 'lucide-react';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import { InlineButtonItemEditor } from './InlineButtonItemEditor';
import { MAX_INLINE_BUTTONS_PER_ROW, canAddButtonInRow } from './inlineButtonsEditorHelpers';

export interface InlineButtonRowCardProps {
  row: TelegramInlineButtonTemplate[];
  rowIdx: number;
  event: TelegramTemplateEventKey;
  onAddButtonInRow: (rowIdx: number) => void;
  onUpdateField: (
    rowIdx: number,
    btnIdx: number,
    patch: Partial<TelegramInlineButtonTemplate>
  ) => void;
  onRemoveButton: (rowIdx: number, btnIdx: number) => void;
  onRemoveRow: (rowIdx: number) => void;
}

export function InlineButtonRowCard({
  row,
  rowIdx,
  event,
  onAddButtonInRow,
  onUpdateField,
  onRemoveButton,
  onRemoveRow,
}: InlineButtonRowCardProps) {
  return (
    <div className="rounded-xl border border-border-subtle bg-surface-card p-3 space-y-2.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-[11px] font-semibold text-ink-muted tabular-nums">
          第 {rowIdx + 1} 行（{row.length} / {MAX_INLINE_BUTTONS_PER_ROW}）
        </span>
        <div className="flex items-center gap-2">
          {canAddButtonInRow(row.length) && (
            <button
              type="button"
              onClick={() => onAddButtonInRow(rowIdx)}
              className="inline-flex items-center gap-1 text-[11px] font-medium text-ink-info hover:underline"
            >
              <Plus className="h-3 w-3" aria-hidden="true" />
              同行加按钮
            </button>
          )}
          <button
            type="button"
            onClick={() => onRemoveRow(rowIdx)}
            className="inline-flex items-center gap-0.5 text-[11px] text-ink-muted hover:text-ink-danger transition-colors"
          >
            <Trash2 className="h-3 w-3" aria-hidden="true" />
            删行
          </button>
        </div>
      </div>

      <div className="space-y-2">
        {row.map((btn, btnIdx) => (
          <InlineButtonItemEditor
            key={`edit-btn-${rowIdx}-${btnIdx}`}
            rowIdx={rowIdx}
            btnIdx={btnIdx}
            button={btn}
            event={event}
            onUpdateField={onUpdateField}
            onRemoveButton={onRemoveButton}
          />
        ))}
      </div>
    </div>
  );
}
