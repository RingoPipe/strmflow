import type { ReactNode } from 'react';
import { Code2, RotateCcw } from 'lucide-react';
import type { TelegramSavedTemplate } from '../../../types/config';
import { ScrollableRegion } from '../../ui/ScrollableRegion';
import { btnPrimaryCls } from '../../ui/styles';
import type {
  TelegramRenderMode,
  TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import { TELEGRAM_EVENT_VARIABLES } from '../telegram-templates/variableCatalog';
import { TelegramSavedTemplatesList } from './TelegramSavedTemplatesList';

export interface TelegramWorkbenchSourcePanelProps {
  eventTabsId: string;
  activeEvent: TelegramTemplateEventKey;
  eventLabel: string;
  parseMode: TelegramRenderMode;
  presetName: string;
  hasCustomStd: boolean;
  hasCustomRich: boolean;
  hasCustomInlineButtons: boolean;
  eventSavedTemplates: TelegramSavedTemplate[];
  activeSavedTemplateId: string;
  activeSavedTemplate: TelegramSavedTemplate | null;
  highlightedTemplate: ReactNode;
  onResetEventTemplates: () => void;
  onOpenStudioForCurrent: () => void;
  onOpenStudioForBlank: () => void;
  onApplySavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onOpenStudioForTemplate: (tpl: TelegramSavedTemplate) => void;
  onDuplicateSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDeleteSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onCopyToken: (token: string) => Promise<void>;
}

export function TelegramWorkbenchSourcePanel({
  eventTabsId,
  activeEvent,
  eventLabel,
  parseMode,
  presetName,
  hasCustomStd,
  hasCustomRich,
  hasCustomInlineButtons,
  eventSavedTemplates,
  activeSavedTemplateId,
  activeSavedTemplate,
  highlightedTemplate,
  onResetEventTemplates,
  onOpenStudioForCurrent,
  onOpenStudioForBlank,
  onApplySavedTemplate,
  onOpenStudioForTemplate,
  onDuplicateSavedTemplate,
  onDeleteSavedTemplate,
  onCopyToken,
}: TelegramWorkbenchSourcePanelProps) {
  const isCustomized = hasCustomRich || hasCustomStd || hasCustomInlineButtons;
  const modeLabel = parseMode === 'rich' ? 'Rich HTML' : '普通 HTML';
  const eventVariables = TELEGRAM_EVENT_VARIABLES[activeEvent];

  return (
    <div
      id={`${eventTabsId}-panel`}
      role="tabpanel"
      aria-labelledby={`${eventTabsId}-tab-${activeEvent}`}
      className="flex-1 flex flex-col rounded-xl border border-border-subtle bg-surface-subtle/35 p-4 space-y-3.5"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5 min-w-0">
          <div className="flex items-center gap-2 flex-wrap">
            <span className="text-xs font-semibold text-ink-primary">
              {eventLabel} · 当前生效模板
            </span>
            <span className="rounded-full bg-surface-card border border-border-subtle px-2 py-0.5 text-[10.5px] font-medium text-ink-secondary">
              {activeSavedTemplate
                ? `我的模板：${activeSavedTemplate.name}`
                : isCustomized
                  ? '已自定义'
                  : `内置预设：${presetName}`}
            </span>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2 shrink-0">
          {(isCustomized || activeSavedTemplate) && (
            <button
              type="button"
              onClick={onResetEventTemplates}
              className="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              恢复预设
            </button>
          )}
          <button type="button" onClick={onOpenStudioForCurrent} className={btnPrimaryCls}>
            <Code2 className="h-3.5 w-3.5" aria-hidden="true" />
            打开模板工作台
          </button>
        </div>
      </div>

      <TelegramSavedTemplatesList
        templates={eventSavedTemplates}
        activeSavedTemplateId={activeSavedTemplateId}
        onOpenStudioForBlank={onOpenStudioForBlank}
        onApplySavedTemplate={onApplySavedTemplate}
        onOpenStudioForTemplate={onOpenStudioForTemplate}
        onDuplicateSavedTemplate={onDuplicateSavedTemplate}
        onDeleteSavedTemplate={onDeleteSavedTemplate}
      />

      <div className="flex-1 flex flex-col space-y-1.5 min-h-0">
        <div className="flex items-center justify-between text-[11px] text-ink-muted">
          <span>当前源码速览（{modeLabel}）</span>
          <button
            type="button"
            onClick={onOpenStudioForCurrent}
            className="inline-flex min-h-[24px] items-center text-ink-info hover:underline"
          >
            全屏编辑与实发测试 →
          </button>
        </div>
        <ScrollableRegion
          as="pre"
          label={`当前源码速览（${modeLabel}）`}
          className="flex-1 min-h-[280px] max-h-[440px] overflow-auto rounded-lg border border-border-subtle bg-surface-canvas/90 p-3 font-mono text-[11.5px] leading-[1.6] text-ink-primary whitespace-pre"
        >
          {highlightedTemplate}
        </ScrollableRegion>
      </div>

      <div className="border-t border-border-subtle/70 pt-3 space-y-1.5">
        <div className="flex items-center justify-between gap-2 text-[11px] font-medium text-ink-muted">
          <span>可用模板变量（点击复制）</span>
          {eventVariables.length > 14 && (
            <button
              type="button"
              onClick={onOpenStudioForCurrent}
              className="inline-flex min-h-[24px] items-center text-ink-info hover:underline tabular-nums"
            >
              全部 {eventVariables.length} 项 →
            </button>
          )}
        </div>
        <div className="flex flex-wrap gap-1.5">
          {eventVariables.slice(0, 14).map((v) => (
            <button
              key={v.token}
              type="button"
              onClick={() => void onCopyToken(v.token)}
              title={`${v.desc}（示例：${v.sample}，点击复制）`}
              className="inline-flex min-h-[24px] items-center gap-1 rounded-md border border-border-subtle bg-surface-card px-2 py-0.5 text-[11px] text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors"
            >
              <span>{v.label}</span>
              <code className="font-mono text-[10px] text-ink-muted">{v.token}</code>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
