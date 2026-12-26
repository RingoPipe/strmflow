import { useId } from 'react';
import { Trash2 } from 'lucide-react';
import type { TelegramInlineButtonTemplate } from '../../../types/config';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { inputCls } from '../../ui/styles';
import type { TelegramTemplateEventKey } from '../telegramTemplateHelpers';
import { isSafeTelegramButtonUrl } from '../validationHelpers';
import { BUTTON_STYLE_OPTIONS, getQuickUrlChips } from './inlineButtonsEditorHelpers';

export interface InlineButtonItemEditorProps {
  rowIdx: number;
  btnIdx: number;
  button: TelegramInlineButtonTemplate;
  event: TelegramTemplateEventKey;
  onUpdateField: (
    rowIdx: number,
    btnIdx: number,
    patch: Partial<TelegramInlineButtonTemplate>
  ) => void;
  onRemoveButton: (rowIdx: number, btnIdx: number) => void;
}

export function InlineButtonItemEditor({
  rowIdx,
  btnIdx,
  button,
  event,
  onUpdateField,
  onRemoveButton,
}: InlineButtonItemEditorProps) {
  const urlErrorId = useId();
  const quickChips = getQuickUrlChips(event);
  const urlUnsafe = button.url.trim().length > 0 && !isSafeTelegramButtonUrl(button.url);

  return (
    <div className="rounded-lg border border-border-subtle/80 bg-surface-subtle/40 p-2.5 space-y-2">
      <div className="grid grid-cols-1 sm:grid-cols-[1fr_1.4fr_auto] gap-2 items-center">
        <input
          type="text"
          aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 文字`}
          value={button.text}
          onChange={(e) => onUpdateField(rowIdx, btnIdx, { text: e.target.value })}
          placeholder="按钮文字（支持 Emoji）"
          className={`${inputCls} h-8 text-xs`}
        />
        <input
          type="text"
          aria-label={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 链接`}
          aria-invalid={urlUnsafe || undefined}
          aria-describedby={urlUnsafe ? urlErrorId : undefined}
          value={button.url}
          onChange={(e) => onUpdateField(rowIdx, btnIdx, { url: e.target.value })}
          placeholder="https://... 或 {{emby_url}}"
          className={`${inputCls} h-8 font-mono text-xs${
            urlUnsafe ? ' !border-red-500 dark:!border-red-500' : ''
          }`}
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
      {urlUnsafe && (
        <p id={urlErrorId} role="alert" className="text-[11px] text-ink-danger">
          按钮链接仅支持 http://、https://、tg:// 或 {'{{变量}}'} 占位符
        </p>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2">
        <ToggleButtonGroup
          ariaLabel={`第 ${rowIdx + 1} 行按钮 ${btnIdx + 1} 配色`}
          className="inline-flex items-center gap-1 text-[11px]"
        >
          <span className="text-ink-muted mr-1">配色</span>
          {BUTTON_STYLE_OPTIONS.map((opt) => (
            <ToggleButton
              key={opt.value || 'default'}
              pressed={(button.style ?? '') === opt.value}
              onClick={() => onUpdateField(rowIdx, btnIdx, { style: opt.value })}
              className={`inline-flex min-h-[24px] items-center rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                (button.style ?? '') === opt.value
                  ? 'border-border-strong bg-surface-accent text-ink-accent'
                  : 'border-border-subtle bg-surface-card text-ink-muted hover:text-ink-primary'
              }`}
            >
              {opt.label}
            </ToggleButton>
          ))}
        </ToggleButtonGroup>

        {quickChips.length > 0 && (
          <div className="flex flex-wrap items-center gap-1 text-[10.5px]">
            {quickChips.map((chip) => (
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
  );
}
