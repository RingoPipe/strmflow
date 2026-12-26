import { FieldInput, FormRow, Switch } from '../../../ui/FormControls';
import { SecretInput } from '../../../ui/SecretInput';
import { inputCls } from '../../../ui/styles';
import type { TelegramConfig } from '../../types';
import { clampEmbyAggregateWindowSecs, parseOptionalThreadId } from './advancedRoutingHelpers';

export interface TelegramAdvancedDeliveryFieldsProps {
  apiBaseUrl: string;
  apiBaseUrlError?: string;
  messageThreadId: number | null | undefined;
  embyAggregateWindowSecs: number;
  tmdbApiKey: string;
  clearTmdbApiKey: boolean;
  enableInlineButtons: boolean;
  disableNotification: boolean;
  protectContent: boolean;
  onPatch: (patch: Partial<TelegramConfig>) => void;
}

export function TelegramAdvancedDeliveryFields({
  apiBaseUrl,
  apiBaseUrlError,
  messageThreadId,
  embyAggregateWindowSecs,
  tmdbApiKey,
  clearTmdbApiKey,
  enableInlineButtons,
  disableNotification,
  protectContent,
  onPatch,
}: TelegramAdvancedDeliveryFieldsProps) {
  return (
    <>
      <FormRow
        label="API 代理地址"
        tip="留空默认 https://api.telegram.org；切换域名时须重新填写 Bot Token"
        error={apiBaseUrlError}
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
              message_thread_id: parseOptionalThreadId(e.target.value),
            })
          }
          placeholder="留空发往主群"
          className={`${inputCls} font-mono tabular-nums lg:text-xs sm:max-w-[200px]`}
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
              emby_aggregate_window_secs: clampEmbyAggregateWindowSecs(e.target.value),
            })
          }
          className={`${inputCls} font-mono text-xs tabular-nums max-w-[140px]`}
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
            aria-pressed={clearTmdbApiKey}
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
    </>
  );
}
