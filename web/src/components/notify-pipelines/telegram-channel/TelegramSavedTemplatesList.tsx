import { Check, Copy, Edit3, Trash2 } from 'lucide-react';
import type { TelegramSavedTemplate } from '../../../types/config';

export interface TelegramSavedTemplatesListProps {
  templates: TelegramSavedTemplate[];
  activeSavedTemplateId: string;
  onOpenStudioForBlank: () => void;
  onApplySavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onOpenStudioForTemplate: (tpl: TelegramSavedTemplate) => void;
  onDuplicateSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDeleteSavedTemplate: (tpl: TelegramSavedTemplate) => void;
}

export function TelegramSavedTemplatesList({
  templates,
  activeSavedTemplateId,
  onOpenStudioForBlank,
  onApplySavedTemplate,
  onOpenStudioForTemplate,
  onDuplicateSavedTemplate,
  onDeleteSavedTemplate,
}: TelegramSavedTemplatesListProps) {
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between text-[11px] text-ink-muted">
        <span className="tabular-nums">我的自定义模板（{templates.length}）</span>
        {templates.length === 0 && (
          <button
            type="button"
            onClick={onOpenStudioForBlank}
            className="inline-flex min-h-[24px] items-center text-ink-info hover:underline"
          >
            从空白创建一个
          </button>
        )}
      </div>
      {templates.length > 0 && (
        <div className="space-y-1.5">
          {templates.map((tpl) => {
            const isActive = activeSavedTemplateId === tpl.id;
            return (
              <div
                key={tpl.id}
                className={`flex items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-xs transition-colors ${
                  isActive
                    ? 'border-border-strong bg-surface-card sf-row-selected'
                    : 'border-border-subtle bg-surface-card/80'
                }`}
              >
                <button
                  type="button"
                  aria-pressed={isActive}
                  onClick={() => onApplySavedTemplate(tpl)}
                  className="flex items-center gap-2 min-w-0 flex-1 text-left"
                >
                  <span
                    className={`inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full border ${
                      isActive
                        ? 'border-surface-accent bg-surface-accent text-ink-accent'
                        : 'border-border-subtle'
                    }`}
                  >
                    {isActive && <Check className="h-2.5 w-2.5" aria-hidden="true" />}
                  </span>
                  <span className="truncate font-medium text-ink-primary">{tpl.name}</span>
                  {isActive && (
                    <span className="rounded border border-border-subtle bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-success shrink-0">
                      生效中
                    </span>
                  )}
                </button>
                <div className="flex items-center gap-0.5 shrink-0">
                  <button
                    type="button"
                    onClick={() => onOpenStudioForTemplate(tpl)}
                    title="在工作台编辑"
                    aria-label={`编辑模板 ${tpl.name}`}
                    className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-subtle hover:text-ink-primary"
                  >
                    <Edit3 className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onClick={() => onDuplicateSavedTemplate(tpl)}
                    title="复制一份"
                    aria-label={`复制模板 ${tpl.name}`}
                    className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-subtle hover:text-ink-primary"
                  >
                    <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onClick={() => onDeleteSavedTemplate(tpl)}
                    title="删除模板"
                    aria-label={`删除模板 ${tpl.name}`}
                    className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-danger hover:text-ink-danger transition-colors"
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
