import { type ReactNode, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, Film, RotateCcw, Send, Sparkles } from 'lucide-react';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Panel,
  SecretInput,
  Switch,
  inputCls,
  selectInlineCls,
  textareaCls,
} from '../UiPrimitives';
import type { TelegramConfig } from './types';
import {
  TELEGRAM_EVENT_VARIABLES,
  TELEGRAM_TEMPLATE_EVENTS,
  TELEGRAM_TEMPLATE_PRESETS,
  getPresetTemplate,
  renderTelegramTemplatePreview,
  type TelegramTemplateEventKey,
} from './telegramTemplateHelpers';

function stripHtmlTags(raw: string): string {
  return raw.replace(/<[^>]+>/g, '');
}

function renderTelegramPreviewLine(line: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  const tokenRe = /(<b>.*?<\/b>|<i>.*?<\/i>|<code>.*?<\/code>)/g;
  let last = 0;
  let m = tokenRe.exec(line);
  let k = 0;
  while (m !== null) {
    if (m.index > last) {
      nodes.push(line.slice(last, m.index));
    }
    const seg = m[0];
    if (seg.startsWith('<b>')) {
      nodes.push(
        <strong key={`b-${k++}`} className="font-semibold text-ink-primary">
          {seg.slice(3, -4)}
        </strong>
      );
    } else if (seg.startsWith('<i>')) {
      nodes.push(
        <em key={`i-${k++}`} className="italic text-ink-muted">
          {seg.slice(3, -4)}
        </em>
      );
    } else if (seg.startsWith('<code>')) {
      nodes.push(
        <code
          key={`c-${k++}`}
          className="rounded bg-blue-500/10 px-1 py-0.5 font-mono text-[11px] text-blue-700 dark:text-sky-300"
        >
          {seg.slice(6, -7)}
        </code>
      );
    }
    last = m.index + seg.length;
    m = tokenRe.exec(line);
  }
  if (last < line.length) {
    nodes.push(line.slice(last));
  }
  return nodes;
}

function TelegramBubblePreview({
  htmlText,
  parseMode,
  isEmbyEvent,
  showEmbyButtons,
}: {
  htmlText: string;
  parseMode: string;
  isEmbyEvent: boolean;
  showEmbyButtons: boolean;
}) {
  const isPlain = parseMode === 'plain';
  const segments = useMemo(() => {
    if (isPlain) {
      return [{ kind: 'text' as const, text: stripHtmlTags(htmlText) }];
    }
    const out: Array<{ kind: 'text' | 'quote'; text: string }> = [];
    const quoteRe = /<blockquote(?:\s+expandable)?>([\s\S]*?)<\/blockquote>/g;
    let last = 0;
    let m = quoteRe.exec(htmlText);
    while (m !== null) {
      if (m.index > last) {
        out.push({ kind: 'text', text: htmlText.slice(last, m.index) });
      }
      out.push({ kind: 'quote', text: m[1].trim() });
      last = m.index + m[0].length;
      m = quoteRe.exec(htmlText);
    }
    if (last < htmlText.length) {
      out.push({ kind: 'text', text: htmlText.slice(last) });
    }
    return out;
  }, [htmlText, isPlain]);

  return (
    <div className="rounded-xl border border-slate-200/90 dark:border-border-subtle bg-[#e7eff7] dark:bg-surface-canvas p-3.5 sm:p-4">
      <div className="mx-auto max-w-[380px] space-y-1.5">
        <div className="flex items-center gap-2 pb-1">
          <span className="inline-flex h-6 w-6 items-center justify-center rounded-full bg-blue-600 text-white shadow-xs">
            <Send className="h-3 w-3" />
          </span>
          <span className="text-xs font-semibold text-slate-700 dark:text-ink-primary">
            StrmFlow Bot
          </span>
          <span className="rounded bg-blue-500/15 px-1.5 py-0.5 text-[10px] font-medium text-blue-700 dark:text-blue-300">
            BOT
          </span>
        </div>

        <div className="overflow-hidden rounded-2xl rounded-tl-sm border border-slate-200/80 dark:border-border-subtle bg-white dark:bg-surface-elevated shadow-sm">
          {isEmbyEvent && (
            <div className="flex items-center justify-between bg-gradient-to-r from-blue-600/90 via-indigo-600/85 to-slate-800 px-3.5 py-5 text-white">
              <div className="space-y-0.5">
                <div className="text-[10px] uppercase tracking-wider text-white/75">
                  Emby Media Poster
                </div>
                <div className="text-xs font-semibold">弹珠汽水瓶里的千岁同学</div>
              </div>
              <Film className="h-7 w-7 text-white/70 shrink-0" />
            </div>
          )}

          <div className="px-3.5 py-2.5 text-[12.5px] leading-relaxed text-slate-700 dark:text-ink-secondary space-y-1.5">
            {segments.map((seg, sIdx) =>
              seg.kind === 'quote' ? (
                <div
                  key={`q-${sIdx}`}
                  className="rounded-md border-l-2 border-blue-500/80 bg-blue-50/70 dark:bg-blue-500/10 px-2.5 py-1.5 text-[12px] text-slate-600 dark:text-ink-secondary space-y-0.5"
                >
                  {seg.text.split('\n').map((line, lIdx) => (
                    <div key={lIdx} className="break-words">
                      {renderTelegramPreviewLine(line)}
                    </div>
                  ))}
                </div>
              ) : (
                <div key={`t-${sIdx}`} className="space-y-0.5">
                  {seg.text.split('\n').map((line, lIdx) =>
                    line.trim() === '' ? (
                      <div key={lIdx} className="h-1.5" />
                    ) : (
                      <div key={lIdx} className="break-words">
                        {isPlain ? line : renderTelegramPreviewLine(line)}
                      </div>
                    )
                  )}
                </div>
              )
            )}
            <div className="flex justify-end pt-0.5 text-[10.5px] text-ink-muted tabular-nums">
              23:20
            </div>
          </div>
        </div>

        {showEmbyButtons && (
          <div className="grid grid-cols-3 gap-1.5">
            {['▶️ Emby 播放', '🎬 TMDB', '🎞️ IMDb'].map((label) => (
              <div
                key={label}
                className="rounded-lg border border-slate-300/60 dark:border-border-subtle bg-white/80 dark:bg-surface-elevated/90 px-2 py-1.5 text-center text-[11px] font-medium text-slate-700 dark:text-ink-primary shadow-2xs"
              >
                {label}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

export function TelegramChannelTab({
  value,
  onChange,
}: {
  value: TelegramConfig;
  onChange: (next: TelegramConfig) => void;
}) {
  const [activeEvent, setActiveEvent] = useState<TelegramTemplateEventKey>('realtime_strm');
  const [showCustomEditor, setShowCustomEditor] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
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
  const parseMode = value.parse_mode || 'html';
  const customTemplates = value.custom_templates ?? {};
  const activeCustomTpl = customTemplates[activeEvent] ?? '';
  const presetTpl = getPresetTemplate(preset, activeEvent);
  const effectiveTpl = activeCustomTpl.trim() ? activeCustomTpl : presetTpl;

  const previewHtml = useMemo(
    () => renderTelegramTemplatePreview(effectiveTpl, activeEvent),
    [effectiveTpl, activeEvent]
  );

  const updateCustomTemplate = (nextText: string) => {
    const nextMap = { ...customTemplates };
    if (nextText.trim() === '') {
      delete nextMap[activeEvent];
    } else {
      nextMap[activeEvent] = nextText;
    }
    onChange({ ...value, custom_templates: nextMap });
  };

  const handleToggleCustomEditor = () => {
    const nextOpen = !showCustomEditor;
    setShowCustomEditor(nextOpen);
    if (nextOpen && !activeCustomTpl.trim()) {
      updateCustomTemplate(presetTpl);
    }
  };

  const insertVariable = (token: string) => {
    const base = activeCustomTpl.trim() ? activeCustomTpl : presetTpl;
    const el = textareaRef.current;
    if (el && typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number') {
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const next = `${base.slice(0, start)}${token}${base.slice(end)}`;
      updateCustomTemplate(next);
      window.requestAnimationFrame(() => {
        el.focus();
        const cursor = start + token.length;
        el.setSelectionRange(cursor, cursor);
      });
      return;
    }
    updateCustomTemplate(`${base}${base.endsWith(' ') || base.endsWith('\n') ? '' : ' '}${token}`);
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
              <h3 className="text-sm font-semibold text-ink-primary">消息排版预设与自定义模板</h3>
            </div>
            <label className="inline-flex items-center gap-2 text-xs text-ink-muted shrink-0">
              <span className="whitespace-nowrap shrink-0">消息格式</span>
              <FieldSelect
                aria-label="Telegram 消息格式"
                value={parseMode}
                onChange={(e) => onChange({ ...value, parse_mode: e.target.value })}
                className={`${selectInlineCls} text-xs w-40`}
              >
                <option value="html">HTML 富文本（推荐）</option>
                <option value="markdown">Markdown（兼容）</option>
                <option value="plain">纯文本</option>
              </FieldSelect>
            </label>
          </div>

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
                      : 'border-slate-200 dark:border-zinc-800 bg-surface-subtle/50 hover:border-blue-400/50'
                  }`}
                >
                  <div className="text-xs font-semibold text-ink-primary">{item.name}</div>
                  <div className="mt-1 text-[11px] leading-relaxed text-ink-muted">{item.desc}</div>
                </button>
              );
            })}
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_410px] gap-4 pt-1 items-start">
            <div className="space-y-3 min-w-0">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-1.5">
                  {TELEGRAM_TEMPLATE_EVENTS.map((ev) => {
                    const isCustom = Boolean(customTemplates[ev.key]?.trim());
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
                <button
                  type="button"
                  onClick={handleToggleCustomEditor}
                  className="text-xs font-medium text-ink-info hover:underline shrink-0"
                >
                  {showCustomEditor ? '收起模板源码' : '自定义模板'}
                </button>
              </div>

              {showCustomEditor ? (
                <div className="space-y-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/40 p-3.5">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[11px] text-ink-muted">在光标处插入变量:</span>
                    {TELEGRAM_EVENT_VARIABLES[activeEvent].map((v) => (
                      <button
                        key={v.token}
                        type="button"
                        onClick={() => insertVariable(v.token)}
                        className="rounded-md border border-slate-200 dark:border-zinc-700 bg-surface-card px-2 py-1 font-mono text-[11px] text-ink-secondary hover:border-blue-400 hover:text-ink-primary transition-colors"
                      >
                        {v.label}
                      </button>
                    ))}
                  </div>

                  <textarea
                    ref={textareaRef}
                    aria-label="自定义 Telegram HTML 模板"
                    rows={9}
                    value={activeCustomTpl}
                    onChange={(e) => updateCustomTemplate(e.target.value)}
                    placeholder={presetTpl}
                    className={`${textareaCls} min-h-[210px] resize-y font-mono text-xs leading-relaxed`}
                  />

                  <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-ink-muted">
                    <span>
                      支持 <code>&lt;b&gt;</code> <code>&lt;code&gt;</code>{' '}
                      <code>&lt;blockquote expandable&gt;</code> 与{' '}
                      <code>{'{{#if 变量}}...{{/if}}'}</code>
                    </span>
                    <button
                      type="button"
                      onClick={() => updateCustomTemplate('')}
                      className="inline-flex items-center gap-1 text-ink-info hover:underline"
                    >
                      <RotateCcw className="h-3 w-3" /> 恢复预设默认
                    </button>
                  </div>
                </div>
              ) : (
                <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-surface-subtle/40 p-3.5 space-y-2 text-xs text-ink-muted leading-relaxed">
                  <div>
                    当前事件「
                    <strong className="text-ink-primary">
                      {TELEGRAM_TEMPLATE_EVENTS.find((e) => e.key === activeEvent)?.label}
                    </strong>
                    」使用
                    {activeCustomTpl.trim()
                      ? '自定义模板'
                      : `「${TELEGRAM_TEMPLATE_PRESETS.find((p) => p.id === preset)?.name ?? '精简卡片'}」预设`}
                    。
                  </div>
                  <div className="text-[11px]">
                    点击右上角「自定义模板」即可在多行代码区直接基于当前预设微调 HTML
                    排版与变量字段，右侧将实时反映最终气泡效果。
                  </div>
                </div>
              )}
            </div>

            <div className="space-y-1.5 min-w-0">
              <div className="flex items-center justify-between text-xs font-medium text-ink-muted">
                <span>Telegram 实时气泡预览</span>
                <span className="text-[11px] font-normal">跟随当前明暗主题</span>
              </div>
              <TelegramBubblePreview
                htmlText={previewHtml}
                parseMode={parseMode}
                isEmbyEvent={activeEvent === 'emby_event'}
                showEmbyButtons={
                  activeEvent === 'emby_event' && value.enable_inline_buttons !== false
                }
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
          <div className="mt-4 pt-4 border-t border-slate-200/80 dark:border-zinc-800 max-w-2xl space-y-1">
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
    </div>
  );
}
