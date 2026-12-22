import { memo, useId, useState } from 'react';
import { CollapsiblePanel, DisclosureChevron } from '../../ui/CollapsiblePanel';
import { DisclosureButton } from '../../ui/DisclosureButton';
import { FieldInput, FormRow, Switch } from '../../ui/FormControls';
import { Panel } from '../../ui/Layout';
import { SecretInput } from '../../ui/SecretInput';
import { inputCls } from '../../ui/styles';
import {
  TELEGRAM_TEMPLATE_EVENTS,
  type TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import type { TelegramConfig } from '../types';

export interface TelegramAdvancedRoutingSectionProps {
  apiBaseUrl: string;
  messageThreadId: number | null | undefined;
  embyAggregateWindowSecs: number;
  tmdbApiKey: string;
  clearTmdbApiKey: boolean;
  enableInlineButtons: boolean;
  disableNotification: boolean;
  protectContent: boolean;
  categoryRoutes: NonNullable<TelegramConfig['category_routes']>;
  onPatch: (patch: Partial<TelegramConfig>) => void;
  onUpdateRoute: (
    cat: TelegramTemplateEventKey,
    patch: { chat_id?: string; message_thread_id?: number | null }
  ) => void;
}

export const TelegramAdvancedRoutingSection = memo(function TelegramAdvancedRoutingSection({
  apiBaseUrl,
  messageThreadId,
  embyAggregateWindowSecs,
  tmdbApiKey,
  clearTmdbApiKey,
  enableInlineButtons,
  disableNotification,
  protectContent,
  categoryRoutes,
  onPatch,
  onUpdateRoute,
}: TelegramAdvancedRoutingSectionProps) {
  const advancedPanelId = useId();
  const [showAdvanced, setShowAdvanced] = useState(() =>
    Boolean(
      apiBaseUrl.trim() ||
      messageThreadId ||
      disableNotification ||
      protectContent ||
      Object.keys(categoryRoutes).length > 0
    )
  );

  return (
    <Panel decorative>
      <DisclosureButton
        expanded={showAdvanced}
        controlsId={advancedPanelId}
        onClick={() => setShowAdvanced((prev) => !prev)}
        className="flex w-full items-center justify-between text-left"
      >
        <div>
          <div className="text-sm font-semibold text-ink-primary">高级发送、防抖聚合与话题路由</div>
          <div className="text-xs text-ink-muted mt-0.5">
            自建 API 代理、超级群 Topic 线程分流、静默推送、内容保护与 Emby 同季连发合并
          </div>
        </div>
        <DisclosureChevron expanded={showAdvanced} className="text-ink-muted" />
      </DisclosureButton>

      <CollapsiblePanel open={showAdvanced} id={advancedPanelId}>
        <div className="mt-4 pt-4 border-t border-border-subtle max-w-2xl space-y-1">
          <FormRow
            label="API 代理地址"
            tip="留空默认 https://api.telegram.org；切换域名时须重新填写 Bot Token"
          >
            <FieldInput
              value={apiBaseUrl}
              onChange={(e) => onPatch({ api_base_url: e.target.value })}
              placeholder="https://api.telegram.org"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="默认 Topic 线程 ID" tip="超级群启用话题 (Topics) 时填写数字 ID">
            <FieldInput
              type="number"
              value={messageThreadId ?? ''}
              onChange={(e) =>
                onPatch({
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
              value={embyAggregateWindowSecs}
              onChange={(e) =>
                onPatch({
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
                  value={tmdbApiKey}
                  onChange={(v) =>
                    onPatch({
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
                  onPatch({
                    tmdb_api_key: '',
                    clear_tmdb_api_key: !clearTmdbApiKey,
                  })
                }
                className={`shrink-0 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
                  clearTmdbApiKey
                    ? 'border-border-danger bg-surface-danger text-ink-danger'
                    : 'border-border-subtle text-ink-muted hover:text-ink-primary'
                }`}
              >
                {clearTmdbApiKey ? '保存时清空' : '清空密钥'}
              </button>
            </div>
          </FormRow>
          <FormRow label="发送选项" group>
            <div className="flex flex-wrap gap-5 pt-1">
              <Switch
                checked={enableInlineButtons}
                onChange={(v) => onPatch({ enable_inline_buttons: v })}
                label="底部内联跳转按钮"
              />
              <Switch
                checked={disableNotification}
                onChange={(v) => onPatch({ disable_notification: v })}
                label="静默推送（无提示音）"
              />
              <Switch
                checked={protectContent}
                onChange={(v) => onPatch({ protect_content: v })}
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
                const route = categoryRoutes[ev.key];
                return (
                  <div
                    key={ev.key}
                    className="grid grid-cols-1 sm:grid-cols-[120px_1fr_140px] items-center gap-2"
                  >
                    <span className="text-xs text-ink-muted">{ev.label}</span>
                    <FieldInput
                      aria-label={`${ev.label} 专属 Chat ID`}
                      value={route?.chat_id ?? ''}
                      onChange={(e) => onUpdateRoute(ev.key, { chat_id: e.target.value })}
                      placeholder="覆盖 Chat ID（留空继承）"
                      className={`${inputCls} font-mono text-xs`}
                    />
                    <FieldInput
                      aria-label={`${ev.label} 专属 Topic ID`}
                      type="number"
                      value={route?.message_thread_id ?? ''}
                      onChange={(e) =>
                        onUpdateRoute(ev.key, {
                          message_thread_id: e.target.value.trim() ? Number(e.target.value) : null,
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
      </CollapsiblePanel>
    </Panel>
  );
});
