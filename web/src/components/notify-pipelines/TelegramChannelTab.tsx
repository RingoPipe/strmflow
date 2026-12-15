import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight, Code2, RotateCcw, Sparkles } from 'lucide-react';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Panel,
  SecretInput,
  Switch,
  btnSecondaryCls,
  inputCls,
  selectInlineCls,
} from '../UiPrimitives';
import { TelegramRichPreview } from './TelegramRichPreview';
import { TelegramTemplateStudioModal } from './TelegramTemplateStudioModal';
import type { NotifyToastFn, TelegramConfig } from './types';
import {
  TELEGRAM_EVENT_SCENARIOS,
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_PARSE_MODES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  getPresetTemplate,
  normalizeTelegramParseMode,
  renderTelegramTemplatePreview,
  type TelegramTemplateEventKey,
} from './telegramTemplateHelpers';

export function TelegramChannelTab({
  value,
  onChange,
  notify,
}: {
  value: TelegramConfig;
  onChange: (next: TelegramConfig) => void;
  notify?: NotifyToastFn;
}) {
  const [activeEvent, setActiveEvent] = useState<TelegramTemplateEventKey>('realtime_strm');
  const [scenarioMap, setScenarioMap] = useState<Record<string, string>>({});
  const [studioOpen, setStudioOpen] = useState(false);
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
    return getPresetTemplate(preset, activeEvent, parseMode);
  }, [parseMode, preset, activeEvent, customTemplates, customRichTemplates]);

  const previewHtml = useMemo(
    () => renderTelegramTemplatePreview(effectiveTpl, activeEvent, activeScenario.key),
    [effectiveTpl, activeEvent, activeScenario.key]
  );

  const handleApplyStudio = ({
    standardTemplate,
    richHtml,
  }: {
    standardTemplate: string;
    richHtml: string;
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
    onChange({
      ...value,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
    });
    notify?.('success', '已更新当前事件模板草稿（点击右上角「保存配置」生效）');
  };

  const handleResetEventTemplates = () => {
    const nextStd = { ...customTemplates };
    const nextRich = { ...customRichTemplates };
    delete nextStd[activeEvent];
    delete nextRich[activeEvent];
    onChange({
      ...value,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
    });
    notify?.('info', '已恢复当前事件为预设默认模板');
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
      <Panel>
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
          <FormRow label="Chat ID" required>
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

      <Panel>
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <Sparkles className="h-4 w-4 text-blue-500 shrink-0" />
              <h3 className="text-sm font-semibold text-ink-primary">消息排版预设与模板工作台</h3>
            </div>
            <label className="inline-flex items-center gap-2 text-xs text-ink-muted shrink-0">
              <span className="whitespace-nowrap shrink-0">消息格式</span>
              <FieldSelect
                aria-label="Telegram 消息格式"
                value={parseMode}
                onChange={(e) => onChange({ ...value, parse_mode: e.target.value })}
                className={`${selectInlineCls} text-xs w-60`}
              >
                {TELEGRAM_PARSE_MODES.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label}
                  </option>
                ))}
              </FieldSelect>
            </label>
          </div>

          <p className="text-[11px] text-ink-muted">{activeModeMeta.hint}</p>

          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2.5">
            {TELEGRAM_TEMPLATE_PRESETS.map((item) => {
              const active = preset === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onChange({ ...value, template_preset: item.id })}
                  aria-pressed={active}
                  className={`rounded-lg border p-3 text-left transition-all ${
                    active
                      ? 'border-blue-500 bg-blue-500/10 ring-1 ring-blue-500/30'
                      : 'border-border-subtle bg-surface-subtle/50 hover:border-blue-400/50'
                  }`}
                >
                  <div className="text-xs font-semibold text-ink-primary">{item.name}</div>
                  <div className="mt-1 text-[11px] leading-relaxed text-ink-muted">{item.desc}</div>
                </button>
              );
            })}
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_420px] gap-4 pt-1 items-start">
            <div className="space-y-3 min-w-0">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
                    const isCustom = Boolean(
                      customTemplates[ev.key]?.trim() || customRichTemplates[ev.key]?.trim()
                    );
                    return (
                      <button
                        key={ev.key}
                        type="button"
                        onClick={() => setActiveEvent(ev.key)}
                        className={`rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                          activeEvent === ev.key
                            ? 'bg-blue-600 text-white'
                            : 'bg-surface-subtle text-ink-secondary hover:text-ink-primary'
                        }`}
                      >
                        {ev.label}
                        {isCustom && <span className="ml-1 opacity-80">•</span>}
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="rounded-xl border border-border-subtle bg-surface-subtle/40 p-4 space-y-3">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="space-y-1 min-w-0">
                    <div className="text-xs font-semibold text-ink-primary">
                      {eventLabel} · 模板配置
                    </div>
                    <div className="text-[11.5px] text-ink-muted leading-relaxed">
                      {hasCustomRich || hasCustomStd ? (
                        <>
                          已启用自定义模板（
                          {[hasCustomStd && '普通模板', hasCustomRich && 'Rich Message']
                            .filter(Boolean)
                            .join(' + ')}
                          ）。
                        </>
                      ) : (
                        <>当前使用「{presetName}」默认模板。</>
                      )}
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-2 shrink-0">
                    {(hasCustomStd || hasCustomRich) && (
                      <button
                        type="button"
                        onClick={handleResetEventTemplates}
                        className="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs text-ink-muted hover:bg-surface-subtle hover:text-ink-primary transition-colors"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        恢复预设
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => setStudioOpen(true)}
                      className={btnSecondaryCls}
                    >
                      <Code2 className="h-3.5 w-3.5 text-blue-500" />
                      打开模板工作台
                    </button>
                  </div>
                </div>

                <div className="border-t border-border-subtle/70 pt-3 space-y-1.5">
                  <div className="text-[11px] font-medium text-ink-muted">
                    当前事件可用规范参数（工作台内支持自由排版与全部 Telegram 元素）：
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {TELEGRAM_EVENT_VARIABLES[activeEvent].slice(0, 12).map((v) => (
                      <span
                        key={v.token}
                        title={`${v.desc}（示例：${v.sample}）`}
                        className="inline-flex items-center gap-1 rounded-md border border-border-subtle bg-surface-card px-2 py-0.5 text-[11px] text-ink-secondary"
                      >
                        <span>{v.label}</span>
                        <code className="font-mono text-[10px] text-ink-muted">{v.token}</code>
                      </span>
                    ))}
                    {TELEGRAM_EVENT_VARIABLES[activeEvent].length > 12 && (
                      <button
                        type="button"
                        onClick={() => setStudioOpen(true)}
                        className="rounded-md border border-dashed border-border-subtle px-2 py-0.5 text-[11px] text-ink-info hover:underline"
                      >
                        +{TELEGRAM_EVENT_VARIABLES[activeEvent].length - 12} 项（工作台查看全部）
                      </button>
                    )}
                  </div>
                </div>
              </div>
            </div>

            <div className="space-y-2 min-w-0">
              <div className="flex items-center justify-between gap-2 text-xs font-medium text-ink-muted">
                <span>Telegram 实时气泡预览</span>
                <div className="inline-flex items-center rounded-md border border-border-subtle bg-surface-canvas p-0.5">
                  {scenarios.map((sc) => (
                    <button
                      key={sc.key}
                      type="button"
                      onClick={() => setScenarioMap((prev) => ({ ...prev, [activeEvent]: sc.key }))}
                      className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                        activeScenario.key === sc.key
                          ? 'bg-surface-card text-ink-primary shadow-2xs'
                          : 'text-ink-muted hover:text-ink-primary'
                      }`}
                    >
                      {sc.label}
                    </button>
                  ))}
                </div>
              </div>
              <TelegramRichPreview
                htmlText={previewHtml}
                parseMode={parseMode}
                isEmbyEvent={activeEvent === 'emby_event'}
                showEmbyButtons={
                  activeEvent === 'emby_event' && value.enable_inline_buttons !== false
                }
                posterTitle={
                  activeScenario.sampleVars.header_name || activeScenario.sampleVars.title
                }
                compact
              />
            </div>
          </div>
        </div>
      </Panel>

      <Panel>
        <button
          type="button"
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
            <ChevronDown className="h-4 w-4 text-ink-muted" />
          ) : (
            <ChevronRight className="h-4 w-4 text-ink-muted" />
          )}
        </button>

        {showAdvanced && (
          <div className="mt-4 pt-4 border-t border-border-subtle max-w-2xl space-y-1">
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
                className={`${inputCls} font-mono text-xs max-w-[200px]`}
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
            <FormRow label="发送选项" group>
              <div className="flex flex-wrap gap-5 pt-1">
                <Switch
                  checked={value.enable_inline_buttons !== false}
                  onChange={(v) => onChange({ ...value, enable_inline_buttons: v })}
                  label="Emby 播放/TMDB 内联按钮"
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

      <TelegramTemplateStudioModal
        open={studioOpen}
        event={activeEvent}
        initialTab={parseMode === 'rich' ? 'rich' : 'standard'}
        telegramConfig={value}
        onApply={handleApplyStudio}
        onClose={() => setStudioOpen(false)}
        notify={notify}
      />
    </div>
  );
}
