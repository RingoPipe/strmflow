import { Plus, Trash2 } from 'lucide-react';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnPrimaryCls, inputCls } from '../../ui/styles';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import type { StudioViewMode } from './useTelegramTemplateStudio';

const BUTTON_STYLE_OPTIONS: Array<{ value: string; label: string }> = [
  { value: '', label: '默认' },
  { value: 'primary', label: '主色蓝' },
  { value: 'success', label: '成功绿' },
  { value: 'danger', label: '警示红' },
];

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
          disabled={buttonsDraft.length >= 8}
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
              <div
                key={`edit-row-${rowIdx}`}
                className="rounded-xl border border-border-subtle bg-surface-card p-3 space-y-2.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] font-semibold text-ink-muted">
                    第 {rowIdx + 1} 行（{row.length} / 4）
                  </span>
                  <div className="flex items-center gap-2">
                    {row.length < 4 && (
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
                    <div
                      key={`edit-btn-${rowIdx}-${btnIdx}`}
                      className="rounded-lg border border-border-subtle/80 bg-surface-subtle/40 p-2.5 space-y-2"
                    >
                      <div className="grid grid-cols-1 sm:grid-cols-[1fr_1.4fr_auto] gap-2 items-center">
                        <input
                          type="text"
                          aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 文字`}
                          value={btn.text}
                          onChange={(e) => onUpdateField(rowIdx, btnIdx, { text: e.target.value })}
                          placeholder="按钮文字（支持 Emoji）"
                          className={`${inputCls} h-8 text-xs`}
                        />
                        <input
                          type="text"
                          aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 链接`}
                          value={btn.url}
                          onChange={(e) => onUpdateField(rowIdx, btnIdx, { url: e.target.value })}
                          placeholder="https://... 或 {{emby_url}}"
                          className={`${inputCls} h-8 font-mono text-xs`}
                        />
                        <button
                          type="button"
                          onClick={() => onRemoveButton(rowIdx, btnIdx)}
                          title="删除该按钮"
                          aria-label={`删除第 ${rowIdx + 1} 行按钮 ${btnIdx + 1}`}
                          className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-border-subtle text-ink-muted hover:border-border-danger hover:text-ink-danger transition-colors"
                        >
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <ToggleButtonGroup
                          ariaLabel={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 配色`}
                          className="inline-flex items-center gap-1 text-[11px]"
                        >
                          <span className="text-ink-muted mr-1">配色</span>
                          {BUTTON_STYLE_OPTIONS.map((opt) => (
                            <ToggleButton
                              key={opt.value || 'default'}
                              pressed={(btn.style ?? '') === opt.value}
                              onClick={() => onUpdateField(rowIdx, btnIdx, { style: opt.value })}
                              className={`inline-flex min-h-[24px] items-center rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                                (btn.style ?? '') === opt.value
                                  ? 'border-border-strong bg-surface-accent text-ink-accent'
                                  : 'border-border-subtle bg-surface-card text-ink-muted hover:text-ink-primary'
                              }`}
                            >
                              {opt.label}
                            </ToggleButton>
                          ))}
                        </ToggleButtonGroup>

                        {event === 'emby_event' && (
                          <div className="flex flex-wrap items-center gap-1 text-[10.5px]">
                            {(
                              [
                                { label: 'Emby 播放', token: '{{emby_url}}' },
                                { label: 'TMDB', token: '{{tmdb_url}}' },
                                { label: 'IMDb', token: '{{imdb_url}}' },
                              ] as const
                            ).map((chip) => (
                              <button
                                key={chip.token}
                                type="button"
                                onClick={() => onUpdateField(rowIdx, btnIdx, { url: chip.token })}
                                className="inline-flex min-h-[24px] items-center rounded border border-border-subtle bg-surface-card px-1.5 py-0.5 text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
                              >
                                填入 {chip.label}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
