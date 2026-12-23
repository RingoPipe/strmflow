import type { WeChatConfig } from './types';
import { WeChatBasicSettingsSection } from './wechat-channel/WeChatBasicSettingsSection';
import { WeChatStyleSection } from './wechat-channel/WeChatStyleSection';

export function WeChatChannelTab({
  value,
  fieldErrors = {},
  onChange,
}: {
  value: WeChatConfig;
  fieldErrors?: Partial<Record<'corpid' | 'agentid', string>>;
  onChange: (next: WeChatConfig) => void;
}) {
  const patchConfig = (patch: Partial<WeChatConfig>) => onChange({ ...value, ...patch });

  return (
    <div className="space-y-4">
      <WeChatBasicSettingsSection value={value} fieldErrors={fieldErrors} onPatch={patchConfig} />
      <WeChatStyleSection value={value} onPatch={patchConfig} />
    </div>
  );
}
