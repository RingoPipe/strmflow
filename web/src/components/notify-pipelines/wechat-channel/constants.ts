export type WeChatPreviewTab = 'emby' | 'sync';

export const WECHAT_MSG_TYPES = [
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

export function normalizeWeChatMsgType(raw?: string): string {
  return (raw || 'auto').trim().toLowerCase();
}

export function getWeChatMsgTypeMeta(msgType: string) {
  return WECHAT_MSG_TYPES.find((t) => t.value === msgType) ?? WECHAT_MSG_TYPES[0];
}
