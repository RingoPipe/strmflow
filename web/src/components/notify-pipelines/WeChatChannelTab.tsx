import type { WeChatConfig } from './types';
import { WeChatBasicSettingsSection } from './wechat-channel/WeChatBasicSettingsSection';
import { WeChatStyleSection } from './wechat-channel/WeChatStyleSection';

export function WeChatChannelTab({
  value,
  fieldErrors = {},
  onChange,
}: {
  value: WeChatConfig;
  fieldErrors?: Partial<
    Record<'corpid' | 'agentid' | 'proxy_url' | 'default_pic_url' | 'default_link_url', string>
  >;
  onChange: (next: WeChatConfig) => void;
}) {
  const patchConfig = (patch: Partial<WeChatConfig>) => onChange({ ...value, ...patch });

  return (
    <div className="space-y-4">
      <WeChatBasicSettingsSection value={value} fieldErrors={fieldErrors} onPatch={patchConfig} />
      <WeChatStyleSection value={value} fieldErrors={fieldErrors} onPatch={patchConfig} />
    </div>
  );
}
