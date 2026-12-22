import { memo, useEffect, useId, useMemo, useState } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import { Code2, Plus, RotateCcw } from 'lucide-react';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types/config';
import { Panel } from '../../ui/Layout';
import { ScrollableRegion } from '../../ui/ScrollableRegion';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnPrimaryCls } from '../../ui/styles';
import { highlightTelegramTemplate } from '../telegramCodeHighlight';
import { TelegramRichPreview, type TelegramPosterStyle } from '../TelegramRichPreview';
import {
  TELEGRAM_EVENT_SCENARIO_META,
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  getDefaultInlineButtons,
  getPresetTemplate,
  renderTelegramTemplateWithVars,
  resolveInlineButtonsWithVars,
  type TelegramRenderMode,
  type TelegramScenarioSpec,
  type TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import { TELEGRAM_EVENT_VARIABLES } from '../telegram-templates/variableCatalog';
import { TelegramSavedTemplatesList } from './TelegramSavedTemplatesList';

type ScenariosMap = Record<TelegramTemplateEventKey, TelegramScenarioSpec[]>;

let cachedScenariosMap: ScenariosMap | null = null;

export interface TelegramTemplateWorkbenchState {
  activeEvent: TelegramTemplateEventKey;
  parseMode: TelegramRenderMode;
  preset: string;
  enableInlineButtons: boolean;
  posterStyle: TelegramPosterStyle;
  customTemplates: Record<string, string>;
  customRichTemplates: Record<string, string>;
  customInlineButtons: Record<string, TelegramInlineButtonTemplate[][]>;
  savedTemplates: TelegramSavedTemplate[];
  activeTemplateIds: Record<string, string>;
}

export interface TelegramTemplateWorkbenchActions {
  onSelectEvent: (event: TelegramTemplateEventKey) => void;
  onParseModeChange: (mode: TelegramRenderMode) => void;
  onPresetChange: (presetId: string) => void;
  onPosterStyleChange: (next: TelegramPosterStyle) => void;
  onOpenStudioForCurrent: () => void;
  onOpenStudioForBlank: () => void;
  onOpenStudioForTemplate: (tpl: TelegramSavedTemplate) => void;
  onApplySavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDuplicateSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onDeleteSavedTemplate: (tpl: TelegramSavedTemplate) => void;
  onResetEventTemplates: () => void;
  onCopyToken: (token: string) => Promise<void>;
}

export interface TelegramTemplateWorkbenchSectionProps {
  state: TelegramTemplateWorkbenchState;
  actions: TelegramTemplateWorkbenchActions;
}

export const TelegramTemplateWorkbenchSection = memo(function TelegramTemplateWorkbenchSection({
  state,
  actions,
}: TelegramTemplateWorkbenchSectionProps) {
  const {
    activeEvent,
    parseMode,
    preset,
    enableInlineButtons,
    posterStyle,
    customTemplates,
    customRichTemplates,
    customInlineButtons,
    savedTemplates,
    activeTemplateIds,
  } = state;
  const {
    onSelectEvent,
    onParseModeChange,
    onPresetChange,
    onPosterStyleChange,
    onOpenStudioForCurrent,
    onOpenStudioForBlank,
    onOpenStudioForTemplate,
    onApplySavedTemplate,
    onDuplicateSavedTemplate,
    onDeleteSavedTemplate,
    onResetEventTemplates,
    onCopyToken,
  } = actions;
  const eventTabsId = useId();
  const [scenarioMap, setScenarioMap] = useState<Record<string, string>>({});
  const [scenariosMap, setScenariosMap] = useState<ScenariosMap | null>(() => cachedScenariosMap);

  useEffect(() => {
    if (scenariosMap) return;
    let cancelled = false;
    void import('../telegram-templates/mockScenarios').then((mod) => {
      cachedScenariosMap = mod.TELEGRAM_EVENT_SCENARIOS;
      if (!cancelled) {
        setScenariosMap(mod.TELEGRAM_EVENT_SCENARIOS);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [scenariosMap]);

  const activeModeMeta =
    TELEGRAM_PARSE_MODES.find((m) => m.value === parseMode) ?? TELEGRAM_PARSE_MODES[0];

  const eventSavedTemplates = useMemo(
    () => savedTemplates.filter((t) => !t.event || t.event === activeEvent),
    [savedTemplates, activeEvent]
  );
  const activeSavedTemplateId = activeTemplateIds[activeEvent] ?? '';
  const activeSavedTemplate = useMemo(
    () => eventSavedTemplates.find((t) => t.id === activeSavedTemplateId) ?? null,
    [eventSavedTemplates, activeSavedTemplateId]
  );

  const hasCustomStd = Boolean(customTemplates[activeEvent]?.trim());
  const hasCustomRich = Boolean(customRichTemplates[activeEvent]?.trim());

  const scenarioMetas = TELEGRAM_EVENT_SCENARIO_META[activeEvent];
  const activeScenarioKey = scenarioMap[activeEvent] ?? scenarioMetas[0]?.key ?? 'single';
  const loadedScenarios = scenariosMap?.[activeEvent];
  const activeScenario = useMemo(
    () => loadedScenarios?.find((s) => s.key === activeScenarioKey) ?? loadedScenarios?.[0] ?? null,
    [loadedScenarios, activeScenarioKey]
  );

  const effectiveTpl = useMemo(() => {
    if (parseMode === 'rich') {
      if (customRichTemplates[activeEvent]?.trim()) return customRichTemplates[activeEvent];
      if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
      return getPresetTemplate(preset, activeEvent, 'rich');
    }
    if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
    return getPresetTemplate(preset, activeEvent, 'standard');
  }, [parseMode, preset, activeEvent, customTemplates, customRichTemplates]);

  const highlightedTemplate = useMemo(
    () => highlightTelegramTemplate(effectiveTpl),
    [effectiveTpl]
  );

  const previewHtml = useMemo(() => {
    if (!activeScenario) return '';
    return renderTelegramTemplateWithVars(effectiveTpl, activeScenario.sampleVars);
  }, [effectiveTpl, activeScenario]);

  const previewButtons = useMemo(() => {
    if (!activeScenario) return [];
    const rawRows = customInlineButtons[activeEvent] ?? getDefaultInlineButtons(activeEvent);
    return resolveInlineButtonsWithVars(rawRows, activeScenario.sampleVars);
  }, [customInlineButtons, activeEvent, activeScenario]);

  const eventLabel =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === activeEvent)?.label ?? '实时同步';
  const presetName =
    TELEGRAM_TEMPLATE_PRESETS.find((p) => p.id === preset)?.name ?? '精简卡片（推荐）';

  return (
    <Panel title="消息模板与预览">
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border-subtle/80 pb-3">
          <div className="space-y-0.5 min-w-0">
            <div className="flex items-center gap-2">
              <h3 className="text-sm font-semibold text-ink-primary">消息模板与预览工作台</h3>
            </div>
            <p className="text-[11.5px] text-ink-muted">{activeModeMeta.hint}</p>
          </div>

          <div
            role="group"
            aria-label="Telegram 消息格式"
            className="inline-flex items-center rounded-lg border border-border-subtle bg-surface-subtle p-0.5 shrink-0"
          >
            {TELEGRAM_PARSE_MODES.map((m) => {
              const active = parseMode === m.value;
              return (
                <button
                  key={m.value}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onParseModeChange(m.value)}
                  className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors whitespace-nowrap border ${
                    active
                      ? 'border-border-default bg-surface-card text-ink-primary shadow-2xs'
                      : 'border-transparent text-ink-secondary hover:text-ink-primary'
                  }`}
                >
                  {m.label}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border-subtle/70 bg-surface-subtle/35 px-3 py-2">
          <div className="flex flex-wrap items-center gap-1.5 min-w-0">
            <span className="text-[11px] font-medium text-ink-muted mr-1 whitespace-nowrap">
              基础预设
            </span>
            {TELEGRAM_TEMPLATE_PRESETS.map((item) => {
              const active = preset === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  title={item.desc}
                  onClick={() => onPresetChange(item.id)}
                  aria-pressed={active}
                  className={`rounded-md px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                    active
                      ? 'bg-surface-card text-ink-primary border border-border-strong'
                      : 'border border-transparent text-ink-secondary hover:bg-surface-card/70 hover:text-ink-primary'
                  }`}
                >
                  {item.name}
                </button>
              );
            })}
          </div>
          <span className="text-[11px] text-ink-muted hidden xl:inline truncate max-w-xs">
            {TELEGRAM_TEMPLATE_PRESETS.find((p) => p.id === preset)?.desc}
          </span>
        </div>

        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_416px] gap-4 items-stretch">
          <div className="flex flex-col space-y-3 min-w-0">
            <div className="flex flex-wrap items-center justify-between gap-2 min-h-[30px]">
              <Tabs.Root
                value={activeEvent}
                onValueChange={(nextValue) => onSelectEvent(nextValue as TelegramTemplateEventKey)}
                activationMode="automatic"
              >
                <Tabs.List
                  loop
                  aria-label="通知事件类型"
                  className="flex flex-wrap items-center gap-1.5"
                >
                  {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
                    const isCustom = Boolean(
                      customTemplates[ev.key]?.trim() ||
                      customRichTemplates[ev.key]?.trim() ||
                      customInlineButtons[ev.key] !== undefined
                    );
                    const isAct = activeEvent === ev.key;
                    return (
                      <Tabs.Trigger
                        key={ev.key}
                        value={ev.key}
                        id={`${eventTabsId}-tab-${ev.key}`}
                        aria-controls={isAct ? `${eventTabsId}-panel` : undefined}
                        className={`rounded-md border px-2.5 min-h-[36px] lg:min-h-[28px] py-1 text-xs font-medium transition-colors ${
                          isAct
                            ? 'border-border-info bg-surface-info text-ink-info'
                            : 'border-transparent bg-surface-subtle text-ink-secondary hover:text-ink-primary'
                        }`}
                      >
                        {ev.label}
                        {isCustom && <span className="ml-1 opacity-80">•</span>}
                      </Tabs.Trigger>
                    );
                  })}
                </Tabs.List>
              </Tabs.Root>
              <button
                type="button"
                onClick={onOpenStudioForBlank}
                className="inline-flex min-h-[28px] items-center gap-1 rounded-md border border-dashed border-border-strong bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors"
              >
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                新建模板
              </button>
            </div>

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
                        : hasCustomRich ||
                            hasCustomStd ||
                            customInlineButtons[activeEvent] !== undefined
                          ? '已自定义'
                          : `内置预设：${presetName}`}
                    </span>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-2 shrink-0">
                  {(hasCustomStd ||
                    hasCustomRich ||
                    customInlineButtons[activeEvent] !== undefined ||
                    activeSavedTemplate) && (
                    <button
                      type="button"
                      onClick={onResetEventTemplates}
                      className="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
                    >
                      <RotateCcw className="h-3.5 w-3.5" />
                      恢复预设
                    </button>
                  )}
                  <button type="button" onClick={onOpenStudioForCurrent} className={btnPrimaryCls}>
                    <Code2 className="h-3.5 w-3.5" />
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
                  <span>当前源码速览（{parseMode === 'rich' ? 'Rich HTML' : '普通 HTML'}）</span>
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
                  label={`当前源码速览（${parseMode === 'rich' ? 'Rich HTML' : '普通 HTML'}）`}
                  className="flex-1 min-h-[280px] max-h-[440px] overflow-auto rounded-lg border border-border-subtle bg-surface-canvas/90 p-3 font-mono text-[11.5px] leading-[1.6] text-ink-primary whitespace-pre"
                >
                  {highlightedTemplate}
                </ScrollableRegion>
              </div>

              <div className="border-t border-border-subtle/70 pt-3 space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-[11px] font-medium text-ink-muted">
                  <span>可用模板变量（点击复制）</span>
                  {TELEGRAM_EVENT_VARIABLES[activeEvent].length > 14 && (
                    <button
                      type="button"
                      onClick={onOpenStudioForCurrent}
                      className="inline-flex min-h-[24px] items-center text-ink-info hover:underline"
                    >
                      全部 {TELEGRAM_EVENT_VARIABLES[activeEvent].length} 项 →
                    </button>
                  )}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {TELEGRAM_EVENT_VARIABLES[activeEvent].slice(0, 14).map((v) => (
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
          </div>

          <div className="flex flex-col gap-3 min-w-0 h-full">
            <div className="flex items-center justify-between gap-2 min-h-[30px] text-xs font-medium text-ink-muted">
              <span>Telegram 实时预览</span>
              <ToggleButtonGroup
                ariaLabel="预览场景"
                className="inline-flex items-center rounded-md border border-border-subtle bg-surface-canvas p-0.5"
              >
                {scenarioMetas.map((sc) => (
                  <ToggleButton
                    key={sc.key}
                    pressed={activeScenarioKey === sc.key}
                    onClick={() => setScenarioMap((prev) => ({ ...prev, [activeEvent]: sc.key }))}
                    className={`inline-flex min-h-[24px] items-center rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                      activeScenarioKey === sc.key
                        ? 'bg-surface-card text-ink-primary shadow-2xs'
                        : 'text-ink-muted hover:text-ink-primary'
                    }`}
                  >
                    {sc.label}
                  </ToggleButton>
                ))}
              </ToggleButtonGroup>
            </div>
            {activeScenario ? (
              <TelegramRichPreview
                htmlText={previewHtml}
                parseMode={parseMode}
                isEmbyEvent={activeEvent === 'emby_event'}
                showEmbyButtons={enableInlineButtons}
                inlineButtons={previewButtons}
                posterStyle={posterStyle}
                onPosterStyleChange={activeEvent === 'emby_event' ? onPosterStyleChange : undefined}
                scenarioKey={activeScenario.key}
                posterTitle={
                  activeScenario.sampleVars.header_name || activeScenario.sampleVars.title
                }
                compact
                className="flex-1"
              />
            ) : (
              <div
                role="status"
                aria-live="polite"
                className="flex-1 min-h-[260px] flex items-center justify-center rounded-xl border border-border-subtle bg-surface-subtle/35 p-4 text-xs text-ink-muted"
              >
                正在加载预览示例…
              </div>
            )}
          </div>
        </div>
      </div>
    </Panel>
  );
});
