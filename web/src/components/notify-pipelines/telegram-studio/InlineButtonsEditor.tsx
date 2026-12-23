import { Plus } from 'lucide-react';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import { btnPrimaryCls } from '../../ui/styles';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import { InlineButtonRowCard } from './InlineButtonRowCard';
import { canAddButtonRow } from './inlineButtonsEditorHelpers';
import type { StudioViewMode } from './useTelegramTemplateStudio';

export interface InlineButtonsEditorProps {
  event: TelegramTemplateEventKey;
  viewMode: StudioViewMode;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  inlineButtonsDisabled: boolean;
  onAddRow: () => void;
  onAddButtonInRow: (rowIdx: number) => void;
  onUpdateField: (
    rowIdx: number,
    btnIdx: number,
    patch: Partial<TelegramInlineButtonTemplate>
  ) => void;
  onRemoveButton: (rowIdx: number, btnIdx: number) => void;
  onRemoveRow: (rowIdx: number) => void;
}

export function InlineButtonsEditor({
  event,
  viewMode,
  buttonsDraft,
  inlineButtonsDisabled,
  onAddRow,
  onAddButtonInRow,
  onUpdateField,
  onRemoveButton,
  onRemoveRow,
}: InlineButtonsEditorProps) {
  return (
    <div
      className={`flex flex-col min-h-0 min-w-0 ${
        viewMode === 'split' ? 'lg:w-[56%] lg:border-r border-border-subtle flex-1' : 'flex-1'
      }`}
    >
      <div className="h-[42px] shrink-0 flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/30 px-4">
        <span className="text-xs font-medium text-ink-secondary truncate">
          底部内联跳转按钮（Inline Keyboard）
        </span>
        <button
          type="button"
          disabled={!canAddButtonRow(buttonsDraft.length)}
          onClick={onAddRow}
          className="inline-flex items-center gap-1 rounded-lg border border-border-subtle bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-primary hover:border-border-strong disabled:opacity-45 transition-colors"
        >
          <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          添加一行
        </button>
      </div>
      <div className="flex-1 overflow-y-auto p-4 space-y-3 bg-surface-canvas/50">
        <div className="text-[11px] text-ink-muted">
          支持在文案与链接中引用变量（如 <code>{'{{emby_url}}'}</code>、
          <code>{'{{tmdb_url}}'}</code>、<code>{'{{imdb_url}}'}</code>
          ）；变量值为空时自动隐藏该按钮。
        </div>

        {inlineButtonsDisabled && (
          <div className="rounded-lg border border-border-warning bg-surface-warning px-3 py-2 text-[11.5px] text-ink-warning">
            当前通道的「内联按钮」总开关处于关闭状态，请在通道页高级选项中开启后才会随通知下发。
          </div>
        )}

        {buttonsDraft.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border-subtle bg-surface-card/60 px-4 py-8 text-center space-y-2">
            <div className="text-xs text-ink-muted">
              当前事件未配置底部按钮（发送消息时不附带按钮）。
            </div>
            <button type="button" onClick={onAddRow} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" />
              添加第一行按钮
            </button>
          </div>
        ) : (
          <div className="space-y-3">
            {buttonsDraft.map((row, rowIdx) => (
              <InlineButtonRowCard
                key={`edit-row-${rowIdx}`}
                row={row}
                rowIdx={rowIdx}
                event={event}
                onAddButtonInRow={onAddButtonInRow}
                onUpdateField={onUpdateField}
                onRemoveButton={onRemoveButton}
                onRemoveRow={onRemoveRow}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
