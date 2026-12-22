import { useState } from 'react';
import { Film, MessageSquare, Sparkles } from 'lucide-react';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { Panel } from '../ui/Layout';
import { SecretInput } from '../ui/SecretInput';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { inputCls, selectCls } from '../ui/styles';
import type { WeChatConfig } from './types';

const WECHAT_MSG_TYPES = [
  {
    value: 'auto',
    label: '自动选择（图文 + Markdown，推荐）',
    hint: 'Emby 入库自动发图文卡片（含封面与跳转链接），同步与告警发彩色 Markdown，超长自动按 UTF-8 字节安全分段',
  },
  {
    value: 'markdown',
    label: 'Markdown 富文本',
    hint: '全部事件使用企业微信 Markdown（支持绿/灰/橙语义着色、标题与引用块）',
  },
  {
    value: 'news',
    label: '图文卡片 (News)',
    hint: '全部事件以单条图文卡片送达，支持自定义默认封面图与点击跳转地址',
  },
  {
    value: 'text',
    label: '纯文本（兼容模式）',
    hint: '无富文本标记的纯文本推送，自动分段防截断',
  },
] as const;

export function WeChatChannelTab({
  value,
  fieldErrors = {},
  onChange,
}: {
  value: WeChatConfig;
  fieldErrors?: Partial<Record<'corpid' | 'agentid', string>>;
  onChange: (next: WeChatConfig) => void;
}) {
  const [previewTab, setPreviewTab] = useState<'emby' | 'sync'>('emby');
  const msgType = (value.msg_type || 'auto').trim().toLowerCase();
  const activeTypeMeta = WECHAT_MSG_TYPES.find((t) => t.value === msgType) ?? WECHAT_MSG_TYPES[0];
  const showNewsCard = msgType === 'news' || (msgType === 'auto' && previewTab === 'emby');

  return (
    <div className="space-y-4">
      <Panel title="企业微信基础配置">
        <div className="max-w-2xl space-y-1">
          <FormRow label="启用">
            <div className="pt-1">
              <Switch
                checked={value.enabled}
                onChange={(v) => onChange({ ...value, enabled: v })}
              />
            </div>
          </FormRow>
          <FormRow label="接入模式">
            <FieldSelect
              value={value.mode}
              onChange={(e) => onChange({ ...value, mode: e.target.value })}
              className={selectCls}
            >
              <option value="app">自建应用 (CorpID + Secret + AgentId)</option>
              <option value="webhook_bot">群机器人 (Webhook Key)</option>
            </FieldSelect>
          </FormRow>
          {value.mode !== 'webhook_bot' ? (
            <>
              <FormRow label="CorpID" required error={fieldErrors.corpid}>
                <FieldInput
                  value={value.corpid}
                  onChange={(e) => onChange({ ...value, corpid: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="AppSecret" tip="已保存的密钥不会回显，留空保存将保留原值">
                <SecretInput
                  value={value.appsecret}
                  onChange={(v) => onChange({ ...value, appsecret: v })}
                  placeholder="留空保持不变"
                />
              </FormRow>
              <FormRow label="AgentId" required error={fieldErrors.agentid}>
                <FieldInput
                  value={value.agentid}
                  onChange={(e) => onChange({ ...value, agentid: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="接收成员">
                <FieldInput
                  value={value.touser}
                  onChange={(e) => onChange({ ...value, touser: e.target.value })}
                  placeholder="@all"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="API 代理地址">
                <FieldInput
                  value={value.proxy_url}
                  onChange={(e) => onChange({ ...value, proxy_url: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
            </>
          ) : (
            <FormRow label="Webhook Key" tip="已保存的密钥不会回显，留空保存将保留原值">
              <SecretInput
                value={value.bot_webhook_key}
                onChange={(v) => onChange({ ...value, bot_webhook_key: v })}
                placeholder="留空保持不变"
              />
            </FormRow>
          )}
          {value.mode === 'webhook_bot' && (
            <FormRow label="API 代理地址" tip="留空则直连企业微信官方接口">
              <FieldInput
                value={value.proxy_url}
                onChange={(e) => onChange({ ...value, proxy_url: e.target.value })}
                placeholder="https://qyapi.weixin.qq.com"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          )}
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
                label="异常告警"
              />
              <Switch
                checked={value.notify_emby_event}
                onChange={(v) => onChange({ ...value, notify_emby_event: v })}
                label="Emby 入库"
              />
            </div>
          </FormRow>
          <FormRow label="屏蔽词过滤">
            <FieldInput
              value={value.filter_words}
              onChange={(e) => onChange({ ...value, filter_words: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </div>
      </Panel>

      <Panel title="消息样式与图文预览">
        <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] gap-5 items-start">
          <div className="space-y-3 min-w-0">
            <div className="flex items-center gap-2">
              <Sparkles className="h-4 w-4 text-emerald-600 dark:text-emerald-400 shrink-0" />
              <h3 className="text-sm font-semibold text-ink-primary">企业微信卡片样式与图文配置</h3>
            </div>
            <div className="space-y-1">
              <FormRow label="消息格式" tip={activeTypeMeta.hint}>
                <FieldSelect
                  aria-label="企业微信消息格式"
                  value={msgType}
                  onChange={(e) => onChange({ ...value, msg_type: e.target.value })}
                  className={selectCls}
                >
                  {WECHAT_MSG_TYPES.map((t) => (
                    <option key={t.value} value={t.value}>
                      {t.label}
                    </option>
                  ))}
                </FieldSelect>
              </FormRow>
              <FormRow label="默认卡片封面" tip="可选公网图片 URL，用于图文卡片无封面时的默认横幅">
                <FieldInput
                  value={value.default_pic_url ?? ''}
                  onChange={(e) => onChange({ ...value, default_pic_url: e.target.value })}
                  placeholder="https://example.com/banner.jpg"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow
                label="默认跳转链接"
                tip="可选，点击图文卡片时打开的默认地址（Emby 事件优先使用播放链接）"
              >
                <FieldInput
                  value={value.default_link_url ?? ''}
                  onChange={(e) => onChange({ ...value, default_link_url: e.target.value })}
                  placeholder="https://emby.example.com"
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
            </div>
          </div>

          <div className="space-y-2 min-w-0">
            <div className="flex items-center justify-between gap-2 text-xs font-medium text-ink-muted">
              <span className="inline-flex items-center gap-1.5">
                <MessageSquare className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                企业微信效果预览
              </span>
              <ToggleButtonGroup
                ariaLabel="企业微信预览场景"
                className="inline-flex rounded-md border border-border-subtle bg-surface-canvas p-0.5"
              >
                <ToggleButton
                  pressed={previewTab === 'emby'}
                  onClick={() => setPreviewTab('emby')}
                  className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                    previewTab === 'emby'
                      ? 'bg-surface-card text-ink-primary shadow-2xs'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  Emby 入库
                </ToggleButton>
                <ToggleButton
                  pressed={previewTab === 'sync'}
                  onClick={() => setPreviewTab('sync')}
                  className={`rounded px-2 py-0.5 text-[11px] font-medium transition-colors ${
                    previewTab === 'sync'
                      ? 'bg-surface-card text-ink-primary shadow-2xs'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  同步播报
                </ToggleButton>
              </ToggleButtonGroup>
            </div>

            <div className="rounded-xl border border-border-subtle bg-surface-canvas p-3.5">
              <div className="overflow-hidden rounded-xl border border-border-subtle bg-surface-card shadow-xs">
                {msgType === 'text' ? (
                  <pre className="px-3.5 py-3 text-xs leading-relaxed whitespace-pre-wrap font-sans text-ink-secondary">
                    {previewTab === 'emby'
                      ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库\n媒体库：动漫番剧 · 剧集\n评分：8.9/10 · 质量：WEB-DL 1080p · 制作组：NC-Raws\n🕒 2026-12-15 09:46:08 · Emby'
                      : '⚡ 实时同步 · Aniup\n模式：实时监听 · 耗时：12ms\n统计：+2 STRM / 元数据 +1\n+ S04E05.strm\n+ S04E06.strm\n🕒 2026-12-15 09:46:08 · StrmFlow'}
                  </pre>
                ) : showNewsCard ? (
                  <>
                    <div className="flex items-end justify-between bg-zinc-900 border-b-2 border-emerald-500/80 px-3.5 py-5 text-white">
                      <div className="min-w-0">
                        <div className="text-[10px] uppercase tracking-wider text-white/70">
                          WeCom News Card
                        </div>
                        <div className="truncate text-xs font-semibold">
                          {previewTab === 'emby'
                            ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                            : '📦 同步完成 · Aniup'}
                        </div>
                      </div>
                      <Film className="h-7 w-7 text-white/60 shrink-0" />
                    </div>
                    <div className="px-3.5 py-2.5 text-xs text-ink-secondary space-y-1">
                      <div className="font-semibold text-ink-primary">
                        {previewTab === 'emby'
                          ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                          : '📦 同步完成 · Aniup'}
                      </div>
                      <div className="text-[11.5px] leading-relaxed text-ink-muted">
                        {previewTab === 'emby'
                          ? '类型：剧集 · 评分：8.9/10 · 媒体库：动漫番剧\n打倒魔王之后，寿命漫长的精灵魔法使芙莉莲踏上新的旅途。'
                          : '模式：全量同步 · 耗时：1.8s · 统计：+6 STRM / -2 STRM'}
                      </div>
                    </div>
                  </>
                ) : (
                  <div className="px-3.5 py-3 text-xs leading-relaxed space-y-1.5 text-ink-secondary">
                    <div className="font-semibold text-ink-primary">
                      {previewTab === 'emby'
                        ? '📺 葬送的芙莉莲 S01 E09-E12 · 新入库'
                        : '⚡ 实时同步 · Aniup'}
                    </div>
                    <div className="border-l-2 border-emerald-500/70 pl-2.5 space-y-0.5 text-[11.5px]">
                      {previewTab === 'emby' ? (
                        <>
                          <div>
                            ⭐ 评分：
                            <span className="font-medium text-ink-success">8.9/10</span> · 📂
                            分类：剧集
                          </div>
                          <div>🗂️ 媒体库：动漫番剧 · 🎬 TMDB：209867</div>
                        </>
                      ) : (
                        <>
                          <div>
                            模式：<strong>实时监听</strong> · 耗时：
                            <span className="text-ink-success">12ms</span>
                          </div>
                          <div>
                            统计：
                            <span className="text-ink-success">+2 STRM / 元数据 +1</span>
                          </div>
                        </>
                      )}
                    </div>
                    {previewTab === 'sync' && (
                      <div className="pt-0.5 text-[11.5px] space-y-0.5">
                        <div className="font-medium text-ink-primary">
                          📁 葬送的芙莉莲 (2023) / Season 4
                        </div>
                        <div className="font-mono text-[11px] pl-2 text-ink-success">
                          + S04E05.strm
                        </div>
                        <div className="font-mono text-[11px] pl-2 text-ink-success">
                          + S04E06.strm
                        </div>
                      </div>
                    )}
                    <div className="pt-1 text-[10.5px] text-ink-muted">
                      🕒 2026-12-15 09:46:08 · StrmFlow
                    </div>
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      </Panel>
    </div>
  );
}
