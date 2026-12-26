import { useState } from 'react';
import { Sparkles } from 'lucide-react';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { Panel } from '../../ui/Layout';
import { inputCls, selectCls } from '../../ui/styles';
import type { WeChatConfig } from '../types';
import {
  WECHAT_MSG_TYPES,
  getWeChatMsgTypeMeta,
  normalizeWeChatMsgType,
  type WeChatPreviewTab,
} from './constants';
import { WeChatMessagePreview } from './WeChatMessagePreview';

export interface WeChatStyleSectionProps {
  value: WeChatConfig;
  fieldErrors?: Partial<Record<'default_pic_url' | 'default_link_url', string>>;
  onPatch: (patch: Partial<WeChatConfig>) => void;
}

export function WeChatStyleSection({ value, fieldErrors = {}, onPatch }: WeChatStyleSectionProps) {
  const [previewTab, setPreviewTab] = useState<WeChatPreviewTab>('emby');
  const msgType = normalizeWeChatMsgType(value.msg_type);
  const activeTypeMeta = getWeChatMsgTypeMeta(msgType);

  return (
    <Panel title="消息样式与图文预览">
      <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_380px] gap-5 items-start">
        <div className="space-y-3 min-w-0">
          <div className="flex items-center gap-2">
            <Sparkles
              className="h-4 w-4 text-emerald-600 dark:text-emerald-400 shrink-0"
              aria-hidden="true"
            />
            <h3 className="text-sm font-semibold text-ink-primary">企业微信卡片样式与图文配置</h3>
          </div>
          <div className="space-y-1">
            <FormRow label="消息格式" tip={activeTypeMeta.hint}>
              <FieldSelect
                aria-label="企业微信消息格式"
                value={msgType}
                onChange={(e) => onPatch({ msg_type: e.target.value })}
                className={selectCls}
              >
                {WECHAT_MSG_TYPES.map((t) => (
                  <option key={t.value} value={t.value}>
                    {t.label}
                  </option>
                ))}
              </FieldSelect>
            </FormRow>
            <FormRow
              label="默认卡片封面"
              tip="可选公网图片 URL，用于图文卡片无封面时的默认横幅"
              error={fieldErrors.default_pic_url}
            >
              <FieldInput
                value={value.default_pic_url ?? ''}
                onChange={(e) => onPatch({ default_pic_url: e.target.value })}
                placeholder="https://example.com/banner.jpg"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
            <FormRow
              label="默认跳转链接"
              tip="可选，点击图文卡片时打开的默认地址（Emby 事件优先使用播放链接）"
              error={fieldErrors.default_link_url}
            >
              <FieldInput
                value={value.default_link_url ?? ''}
                onChange={(e) => onPatch({ default_link_url: e.target.value })}
                placeholder="https://emby.example.com"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>
          </div>
        </div>

        <WeChatMessagePreview
          msgType={msgType}
          previewTab={previewTab}
          onPreviewTabChange={setPreviewTab}
        />
      </div>
    </Panel>
  );
}
