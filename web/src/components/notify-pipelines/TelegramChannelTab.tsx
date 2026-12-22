import { useId, useMemo, useRef, useState } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Copy,
  Edit3,
  Plus,
  RotateCcw,
  Trash2,
} from 'lucide-react';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../types';
import { copyToClipboard } from '../../utils/clipboard';
import {
  DisclosureButton,
  FieldInput,
  FormRow,
  LazyModalPresence,
  Panel,
  ScrollableRegion,
  SecretInput,
  Switch,
  ToggleButton,
  ToggleButtonGroup,
  btnPrimaryCls,
  inputCls,
} from '../UiPrimitives';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyModalSlot } from '../ui/LazyModalSlot';
import { highlightTelegramTemplate } from './telegramCodeHighlight';
import { TelegramRichPreview, type TelegramPosterStyle } from './TelegramRichPreview';
import type { NotifyToastFn, TelegramConfig } from './types';

const telegramTemplateStudioModalLoader = createRetryableLazy(() =>
  import('./TelegramTemplateStudioModal').then((m) => ({ default: m.TelegramTemplateStudioModal }))
);
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  getDefaultInlineButtons,
  getPresetTemplate,
  normalizeTelegramParseMode,
  renderTelegramTemplatePreview,
  resolveInlineButtonsPreview,
  type TelegramTemplateEventKey,
} from './telegramTemplateHelpers';

function makeSavedTemplateId(): string {
  return `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

export function TelegramChannelTab({
  value,
  fieldErrors = {},
  onChange,
  notify,
}: {
  value: TelegramConfig;
  fieldErrors?: Partial<Record<'chat_id', string>>;
  onChange: (next: TelegramConfig) => void;
  notify?: NotifyToastFn;
}) {
  const [activeEvent, setActiveEvent] = useState<TelegramTemplateEventKey>('realtime_strm');
  const eventTabsId = useId();
  const advancedPanelId = useId();
  const [scenarioMap, setScenarioMap] = useState<Record<string, string>>({});
  const [studioOpen, setStudioOpen] = useState(false);
  const [studioStartBlank, setStudioStartBlank] = useState(false);
  const [editingTemplate, setEditingTemplate] = useState<TelegramSavedTemplate | null>(null);
  const studioTriggerRef = useRef<HTMLElement | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(() =>
    Boolean(
      value.api_base_url?.trim() ||
      value.message_thread_id ||
      value.disable_notification ||
      value.protect_content ||
      Object.keys(value.category_routes ?? {}).length > 0
    )
  );

  const preset = value.template_preset || 'compact';
  const parseMode = normalizeTelegramParseMode(value.parse_mode);
  const activeModeMeta =
    TELEGRAM_PARSE_MODES.find((m) => m.value === parseMode) ?? TELEGRAM_PARSE_MODES[0];

  const customTemplates = useMemo(() => value.custom_templates ?? {}, [value.custom_templates]);
  const customRichTemplates = useMemo(
    () => value.custom_rich_templates ?? {},
    [value.custom_rich_templates]
  );
  const customInlineButtons = useMemo(
    () => value.custom_inline_buttons ?? {},
    [value.custom_inline_buttons]
  );
  const savedTemplates = useMemo(() => value.saved_templates ?? [], [value.saved_templates]);
  const activeTemplateIds = useMemo(
    () => value.active_template_ids ?? {},
    [value.active_template_ids]
  );
  const posterStyle: TelegramPosterStyle =
    value.emby_poster_style === 'poster' ? 'poster' : 'backdrop';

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

  const scenarios = TELEGRAM_EVENT_SCENARIOS[activeEvent];
  const activeScenarioKey = scenarioMap[activeEvent] ?? scenarios[0]?.key ?? 'single';
  const activeScenario = scenarios.find((s) => s.key === activeScenarioKey) ?? scenarios[0];

  const effectiveTpl = useMemo(() => {
    if (parseMode === 'rich') {
      if (customRichTemplates[activeEvent]?.trim()) return customRichTemplates[activeEvent];
      if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
      return getPresetTemplate(preset, activeEvent, 'rich');
    }
    if (customTemplates[activeEvent]?.trim()) return customTemplates[activeEvent];
    return getPresetTemplate(preset, activeEvent, 'standard');
  }, [parseMode, preset, activeEvent, customTemplates, customRichTemplates]);

  const previewHtml = useMemo(
    () => renderTelegramTemplatePreview(effectiveTpl, activeEvent, activeScenario.key),
    [effectiveTpl, activeEvent, activeScenario.key]
  );

  const previewButtons = useMemo(() => {
    const rawRows = customInlineButtons[activeEvent] ?? getDefaultInlineButtons(activeEvent);
    return resolveInlineButtonsPreview(rawRows, activeEvent, activeScenario.key);
  }, [customInlineButtons, activeEvent, activeScenario.key]);

  const handlePosterStyleChange = (next: TelegramPosterStyle) => {
    onChange({ ...value, emby_poster_style: next });
  };

  const openStudio = (tpl: TelegramSavedTemplate | null, blank = false) => {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    studioTriggerRef.current =
      active instanceof HTMLElement && active !== document.body ? active : null;
    setEditingTemplate(tpl);
    setStudioStartBlank(blank);
    setStudioOpen(true);
  };

  const closeStudio = () => {
    const target = studioTriggerRef.current;
    studioTriggerRef.current = null;
    setStudioOpen(false);
    setEditingTemplate(null);
    setStudioStartBlank(false);
    if (target?.isConnected) {
      queueMicrotask(() => {
        if (
          target.isConnected &&
          (!document.activeElement || document.activeElement === document.body)
        ) {
          target.focus();
        }
      });
    }
  };

  const openStudioForCurrent = () => openStudio(activeSavedTemplate, false);
  const openStudioForBlank = () => openStudio(null, true);
  const openStudioForTemplate = (tpl: TelegramSavedTemplate) => openStudio(tpl, false);

  const handleApplyStudio = ({
    standardTemplate,
    richHtml,
    inlineButtons,
  }: {
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => {
    const nextStd = { ...customTemplates };
    if (standardTemplate.trim() === '') {
      delete nextStd[activeEvent];
    } else {
      nextStd[activeEvent] = standardTemplate;
    }
    const nextRich = { ...customRichTemplates };
    if (richHtml.trim() === '') {
      delete nextRich[activeEvent];
    } else {
      nextRich[activeEvent] = richHtml;
    }
    const nextButtons = { ...customInlineButtons };
    if (inlineButtons === null || inlineButtons === undefined) {
      delete nextButtons[activeEvent];
    } else {
      nextButtons[activeEvent] = inlineButtons;
    }
    const nextActiveIds = { ...activeTemplateIds };
    delete nextActiveIds[activeEvent];
    onChange({
      ...value,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
      active_template_ids: nextActiveIds,
    });
    notify?.('success', '已更新当前事件模板草稿（点击右上角「保存配置」生效）');
  };

  const handleSaveAsTemplate = ({
    id,
    name,
    event,
    standardTemplate,
    richHtml,
    inlineButtons,
  }: {
    id?: string;
    name: string;
    event: TelegramTemplateEventKey;
    standardTemplate: string;
    richHtml: string;
    inlineButtons?: TelegramInlineButtonTemplate[][] | null;
  }) => {
    const targetId = id || makeSavedTemplateId();
    const record: TelegramSavedTemplate = {
      id: targetId,
      name,
      event,
      standard_template: standardTemplate,
      rich_html: richHtml,
      inline_buttons: inlineButtons ?? null,
    };
    const exists = savedTemplates.some((t) => t.id === targetId);
    const nextSaved = exists
      ? savedTemplates.map((t) => (t.id === targetId ? record : t))
      : [record, ...savedTemplates];
    const nextStd = { ...customTemplates, [event]: standardTemplate };
    const nextRich = { ...customRichTemplates, [event]: richHtml };
    const nextButtons = { ...customInlineButtons };
    if (inlineButtons === null || inlineButtons === undefined) {
      delete nextButtons[event];
    } else {
      nextButtons[event] = inlineButtons;
    }
    const nextActiveIds = { ...activeTemplateIds, [event]: targetId };
    onChange({
      ...value,
      saved_templates: nextSaved,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
      active_template_ids: nextActiveIds,
    });
    notify?.('success', `已保存并应用自定义模板「${name}」（点击右上角「保存配置」持久化）`);
  };

  const handleApplySavedTemplate = (tpl: TelegramSavedTemplate) => {
    const nextStd = { ...customTemplates };
    if (tpl.standard_template.trim()) {
      nextStd[activeEvent] = tpl.standard_template;
    } else {
      delete nextStd[activeEvent];
    }
    const nextRich = { ...customRichTemplates };
    if (tpl.rich_html.trim()) {
      nextRich[activeEvent] = tpl.rich_html;
    } else {
      delete nextRich[activeEvent];
    }
    const nextButtons = { ...customInlineButtons };
    if (tpl.inline_buttons) {
      nextButtons[activeEvent] = tpl.inline_buttons;
    } else {
      delete nextButtons[activeEvent];
    }
    onChange({
      ...value,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
      active_template_ids: { ...activeTemplateIds, [activeEvent]: tpl.id },
    });
    notify?.('success', `已切换为我的模板「${tpl.name}」`);
  };

  const handleDuplicateSavedTemplate = (tpl: TelegramSavedTemplate) => {
    const copyRecord: TelegramSavedTemplate = {
      ...tpl,
      id: makeSavedTemplateId(),
      name: `${tpl.name} 副本`,
      event: activeEvent,
    };
    onChange({
      ...value,
      saved_templates: [copyRecord, ...savedTemplates],
    });
    notify?.('info', `已复制模板「${copyRecord.name}」`);
  };

  const handleDeleteSavedTemplate = (tpl: TelegramSavedTemplate) => {
    const nextSaved = savedTemplates.filter((t) => t.id !== tpl.id);
    const nextActiveIds = { ...activeTemplateIds };
    const nextStd = { ...customTemplates };
    const nextRich = { ...customRichTemplates };
    const nextButtons = { ...customInlineButtons };
    for (const [evKey, activeId] of Object.entries(nextActiveIds)) {
      if (activeId === tpl.id) {
        delete nextActiveIds[evKey];
        delete nextStd[evKey];
        delete nextRich[evKey];
        delete nextButtons[evKey];
      }
    }
    onChange({
      ...value,
      saved_templates: nextSaved,
      active_template_ids: nextActiveIds,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
    });
    notify?.('info', `已删除自定义模板「${tpl.name}」`);
  };

  const handleResetEventTemplates = () => {
    const nextStd = { ...customTemplates };
    const nextRich = { ...customRichTemplates };
    const nextButtons = { ...customInlineButtons };
    const nextActiveIds = { ...activeTemplateIds };
    delete nextStd[activeEvent];
    delete nextRich[activeEvent];
    delete nextButtons[activeEvent];
    delete nextActiveIds[activeEvent];
    onChange({
      ...value,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
      active_template_ids: nextActiveIds,
    });
    notify?.('info', '已恢复当前事件为预设默认模板');
  };

  const handleCopyToken = async (token: string) => {
    const ok = await copyToClipboard(token);
    if (ok) {
      notify?.('info', `已复制变量 ${token}`);
    }
  };

  const updateRoute = (
    cat: TelegramTemplateEventKey,
    patch: { chat_id?: string; message_thread_id?: number | null }
  ) => {
    const routes = { ...(value.category_routes ?? {}) };
    const merged = { ...(routes[cat] ?? {}), ...patch };
    if (!merged.chat_id?.trim() && !merged.message_thread_id) {
      delete routes[cat];
    } else {
      routes[cat] = merged;
    }
    onChange({ ...value, category_routes: routes });
  };

  const eventLabel =
    TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === activeEvent)?.label ?? '实时同步';
  const presetName =
    TELEGRAM_TEMPLATE_PRESETS.find((p) => p.id === preset)?.name ?? '精简卡片（推荐）';

  return (
    <div className="space-y-4">
      <Panel title="Telegram 基础配置">
        <div className="max-w-2xl space-y-1">
          <FormRow label="启用">
            <div className="pt-1">
              <Switch
                checked={value.enabled}
                onChange={(v) => onChange({ ...value, enabled: v })}
              />
            </div>
          </FormRow>
          <FormRow label="Bot Token" tip="已保存的密钥不会回显，留空保存将保留原值">
            <SecretInput
              value={value.bot_token}
              onChange={(v) => onChange({ ...value, bot_token: v })}
              placeholder="留空保持不变"
            />
          </FormRow>
          <FormRow label="Chat ID" required error={fieldErrors.chat_id}>
            <FieldInput
              value={value.chat_id}
              onChange={(e) => onChange({ ...value, chat_id: e.target.value })}
              placeholder="-1001234567890"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="用户白名单 ID" tip="逗号分隔">
            <FieldInput
              value={value.user_whitelist}
              onChange={(e) => onChange({ ...value, user_whitelist: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="使用系统代理">
            <div className="pt-1">
              <Switch
                checked={value.use_google_proxy}
                onChange={(v) => onChange({ ...value, use_google_proxy: v })}
              />
            </div>
          </FormRow>
          <FormRow label="推送事件" group>
            <div className="flex flex-wrap gap-5 pt-1">
              <Switch
                checked={value.notify_realtime_strm}
                onChange={(v) => onChange({ ...value, notify_realtime_strm: v })}
                label="增量变更"
              />
              <Switch
                checked={value.notify_sync_task}
                onChange={(v) => onChange({ ...value, notify_sync_task: v })}
                label="全量任务"
              />
              <Switch
                checked={value.notify_circuit_breaker}
                onChange={(v) => onChange({ ...value, notify_circuit_breaker: v })}
                label="异常与拦截告警"
              />
              <Switch
                checked={value.notify_emby_event}
                onChange={(v) => onChange({ ...value, notify_emby_event: v })}
                label="Emby 入库"
              />
            </div>
          </FormRow>
          <FormRow label="屏蔽词过滤" tip="分号或换行分隔，支持正则表达式">
            <FieldInput
              value={value.filter_words}
              onChange={(e) => onChange({ ...value, filter_words: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </div>
      </Panel>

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
                    onClick={() => onChange({ ...value, parse_mode: m.value })}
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
                    onClick={() => onChange({ ...value, template_preset: item.id })}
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
                  onValueChange={(nextValue) =>
                    setActiveEvent(nextValue as TelegramTemplateEventKey)
                  }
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
                  onClick={openStudioForBlank}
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
                        onClick={handleResetEventTemplates}
                        className="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        恢复预设
                      </button>
                    )}
                    <button type="button" onClick={openStudioForCurrent} className={btnPrimaryCls}>
                      <Code2 className="h-3.5 w-3.5" />
                      打开模板工作台
                    </button>
                  </div>
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[11px] text-ink-muted">
                    <span>我的自定义模板（{eventSavedTemplates.length}）</span>
                    {eventSavedTemplates.length === 0 && (
                      <button
                        type="button"
                        onClick={openStudioForBlank}
                        className="inline-flex min-h-[24px] items-center text-ink-info hover:underline"
                      >
                        从空白创建一个
                      </button>
                    )}
                  </div>
                  {eventSavedTemplates.length > 0 && (
                    <div className="space-y-1.5">
                      {eventSavedTemplates.map((tpl) => {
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
                              onClick={() => handleApplySavedTemplate(tpl)}
                              className="flex items-center gap-2 min-w-0 flex-1 text-left"
                            >
                              <span
                                className={`inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full border ${
                                  isActive
                                    ? 'border-surface-accent bg-surface-accent text-ink-accent'
                                    : 'border-border-subtle'
                                }`}
                              >
                                {isActive && <Check className="h-2.5 w-2.5" />}
                              </span>
                              <span className="truncate font-medium text-ink-primary">
                                {tpl.name}
                              </span>
                              {isActive && (
                                <span className="rounded border border-border-subtle bg-surface-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-success shrink-0">
                                  生效中
                                </span>
                              )}
                            </button>
                            <div className="flex items-center gap-0.5 shrink-0">
                              <button
                                type="button"
                                onClick={() => openStudioForTemplate(tpl)}
                                title="在工作台编辑"
                                aria-label={`编辑模板 ${tpl.name}`}
                                className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-subtle hover:text-ink-primary"
                              >
                                <Edit3 className="h-3.5 w-3.5" />
                              </button>
                              <button
                                type="button"
                                onClick={() => handleDuplicateSavedTemplate(tpl)}
                                title="复制一份"
                                aria-label={`复制模板 ${tpl.name}`}
                                className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-subtle hover:text-ink-primary"
                              >
                                <Copy className="h-3.5 w-3.5" />
                              </button>
                              <button
                                type="button"
                                onClick={() => handleDeleteSavedTemplate(tpl)}
                                title="删除模板"
                                aria-label={`删除模板 ${tpl.name}`}
                                className="inline-flex h-6 w-6 items-center justify-center rounded text-ink-muted hover:bg-surface-danger hover:text-ink-danger transition-colors"
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>

                <div className="flex-1 flex flex-col space-y-1.5 min-h-0">
                  <div className="flex items-center justify-between text-[11px] text-ink-muted">
                    <span>当前源码速览（{parseMode === 'rich' ? 'Rich HTML' : '普通 HTML'}）</span>
                    <button
                      type="button"
                      onClick={openStudioForCurrent}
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
                    {highlightTelegramTemplate(effectiveTpl)}
                  </ScrollableRegion>
                </div>

                <div className="border-t border-border-subtle/70 pt-3 space-y-1.5">
                  <div className="flex items-center justify-between gap-2 text-[11px] font-medium text-ink-muted">
                    <span>可用模板变量（点击复制）</span>
                    {TELEGRAM_EVENT_VARIABLES[activeEvent].length > 14 && (
                      <button
                        type="button"
                        onClick={openStudioForCurrent}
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
                        onClick={() => void handleCopyToken(v.token)}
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
                  {scenarios.map((sc) => (
                    <ToggleButton
                      key={sc.key}
                      pressed={activeScenario.key === sc.key}
                      onClick={() => setScenarioMap((prev) => ({ ...prev, [activeEvent]: sc.key }))}
                      className={`inline-flex min-h-[24px] items-center rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                        activeScenario.key === sc.key
                          ? 'bg-surface-card text-ink-primary shadow-2xs'
                          : 'text-ink-muted hover:text-ink-primary'
                      }`}
                    >
                      {sc.label}
                    </ToggleButton>
                  ))}
                </ToggleButtonGroup>
              </div>
              <TelegramRichPreview
                htmlText={previewHtml}
                parseMode={parseMode}
                isEmbyEvent={activeEvent === 'emby_event'}
                showEmbyButtons={value.enable_inline_buttons !== false}
                inlineButtons={previewButtons}
                posterStyle={posterStyle}
                onPosterStyleChange={
                  activeEvent === 'emby_event' ? handlePosterStyleChange : undefined
                }
                scenarioKey={activeScenario.key}
                posterTitle={
                  activeScenario.sampleVars.header_name || activeScenario.sampleVars.title
                }
                compact
                className="flex-1"
              />
            </div>
          </div>
        </div>
      </Panel>

      <Panel decorative>
        <DisclosureButton
          expanded={showAdvanced}
          controlsId={advancedPanelId}
          onClick={() => setShowAdvanced((prev) => !prev)}
          className="flex w-full items-center justify-between text-left"
        >
          <div>
            <div className="text-sm font-semibold text-ink-primary">
              高级发送、防抖聚合与话题路由
            </div>
            <div className="text-xs text-ink-muted mt-0.5">
              自建 API 代理、超级群 Topic 线程分流、静默推送、内容保护与 Emby 同季连发合并
            </div>
          </div>
          {showAdvanced ? (
            <ChevronDown className="h-4 w-4 text-ink-muted" aria-hidden="true" />
          ) : (
            <ChevronRight className="h-4 w-4 text-ink-muted" aria-hidden="true" />
          )}
        </DisclosureButton>

        {showAdvanced && (
          <div
            id={advancedPanelId}
            className="mt-4 pt-4 border-t border-border-subtle max-w-2xl space-y-1"
          >
            <FormRow
              label="API 代理地址"
              tip="留空默认 https://api.telegram.org；切换域名时须重新填写 Bot Token"
            >
              <FieldInput
                value={value.api_base_url ?? ''}
                onChange={(e) => onChange({ ...value, api_base_url: e.target.value })}
                placeholder="https://api.telegram.org"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow label="默认 Topic 线程 ID" tip="超级群启用话题 (Topics) 时填写数字 ID">
              <FieldInput
                type="number"
                value={value.message_thread_id ?? ''}
                onChange={(e) =>
                  onChange({
                    ...value,
                    message_thread_id: e.target.value.trim() ? Number(e.target.value) : null,
                  })
                }
                placeholder="留空发往主群"
                className={`${inputCls} font-mono lg:text-xs sm:max-w-[200px]`}
              />
            </FormRow>
            <FormRow
              label="Emby 聚合窗口 (秒)"
              tip="同番剧同季连发入库在窗口内合并为 1 条卡片（如 S01 E01-E12），填 0 关闭"
            >
              <FieldInput
                type="number"
                min={0}
                max={30}
                value={value.emby_aggregate_window_secs ?? 5}
                onChange={(e) =>
                  onChange({
                    ...value,
                    emby_aggregate_window_secs: Math.max(
                      0,
                      Math.min(30, Number(e.target.value) || 0)
                    ),
                  })
                }
                className={`${inputCls} font-mono text-xs max-w-[140px]`}
              />
            </FormRow>
            <FormRow
              label="TMDB API Key"
              tip="选填：支持 TMDB v3 Key 或 v4 Read Token；填后可不依赖 Emby 刮削直接获取 16:9 高清横版图（留空保留已存密钥）"
            >
              <div className="flex items-center gap-2">
                <div className="flex-1 min-w-0">
                  <SecretInput
                    value={value.tmdb_api_key ?? ''}
                    onChange={(v) =>
                      onChange({
                        ...value,
                        tmdb_api_key: v,
                        clear_tmdb_api_key: false,
                      })
                    }
                    placeholder="留空则保持已配置密钥或跳过 TMDB"
                  />
                </div>
                <button
                  type="button"
                  onClick={() =>
                    onChange({
                      ...value,
                      tmdb_api_key: '',
                      clear_tmdb_api_key: !value.clear_tmdb_api_key,
                    })
                  }
                  className={`shrink-0 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    value.clear_tmdb_api_key
                      ? 'border-border-danger bg-surface-danger text-ink-danger'
                      : 'border-border-subtle text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  {value.clear_tmdb_api_key ? '保存时清空' : '清空密钥'}
                </button>
              </div>
            </FormRow>
            <FormRow label="发送选项" group>
              <div className="flex flex-wrap gap-5 pt-1">
                <Switch
                  checked={value.enable_inline_buttons !== false}
                  onChange={(v) => onChange({ ...value, enable_inline_buttons: v })}
                  label="底部内联跳转按钮"
                />
                <Switch
                  checked={Boolean(value.disable_notification)}
                  onChange={(v) => onChange({ ...value, disable_notification: v })}
                  label="静默推送（无提示音）"
                />
                <Switch
                  checked={Boolean(value.protect_content)}
                  onChange={(v) => onChange({ ...value, protect_content: v })}
                  label="内容保护（禁止转发）"
                />
              </div>
            </FormRow>

            <div className="pt-3 space-y-2">
              <div className="text-xs font-medium text-ink-secondary">
                按事件分类分流（可选，留空继承上方默认 Chat ID 与线程 ID）
              </div>
              <div className="space-y-2">
                {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
                  const route = value.category_routes?.[ev.key];
                  return (
                    <div
                      key={ev.key}
                      className="grid grid-cols-1 sm:grid-cols-[120px_1fr_140px] items-center gap-2"
                    >
                      <span className="text-xs text-ink-muted">{ev.label}</span>
                      <FieldInput
                        aria-label={`${ev.label} 专属 Chat ID`}
                        value={route?.chat_id ?? ''}
                        onChange={(e) => updateRoute(ev.key, { chat_id: e.target.value })}
                        placeholder="覆盖 Chat ID（留空继承）"
                        className={`${inputCls} font-mono text-xs`}
                      />
                      <FieldInput
                        aria-label={`${ev.label} 专属 Topic ID`}
                        type="number"
                        value={route?.message_thread_id ?? ''}
                        onChange={(e) =>
                          updateRoute(ev.key, {
                            message_thread_id: e.target.value.trim()
                              ? Number(e.target.value)
                              : null,
                          })
                        }
                        placeholder="Topic ID"
                        className={`${inputCls} font-mono text-xs`}
                      />
                    </div>
                  );
                })}
              </div>
            </div>
          </div>
        )}
      </Panel>

      <LazyModalPresence open={studioOpen}>
        {(isOpen) => (
          <LazyModalSlot
            loader={telegramTemplateStudioModalLoader}
            open={isOpen}
            label="通知模板工作台"
            contextDescription="当前 Telegram 通道配置已保留"
            onClose={closeStudio}
            render={(StudioModal) => (
              <StudioModal
                open={isOpen}
                event={activeEvent}
                initialTab={parseMode === 'rich' ? 'rich' : 'standard'}
                telegramConfig={value}
                editingTemplate={editingTemplate}
                startBlank={studioStartBlank}
                onPosterStyleChange={handlePosterStyleChange}
                onApply={handleApplyStudio}
                onSaveAsTemplate={handleSaveAsTemplate}
                onClose={closeStudio}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
