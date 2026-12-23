import type { AppConfig, StrmDefaultsConfig } from '../../types/config';
import { AuthSecuritySection } from './AuthSecuritySection';
import { BackupRestoreSection } from './BackupRestoreSection';
import { LoggingPolicySection } from './LoggingPolicySection';
import { NetworkProxySection } from './NetworkProxySection';
import { SyncDefaultsSection } from './SyncDefaultsSection';
import { SystemUpdateSection } from './SystemUpdateSection';
import { WebhookWatchSection } from './WebhookWatchSection';
import type { SettingsSection } from './systemSettingsTypes';

export interface SystemSettingsSectionBodyProps {
  section: SettingsSection;
  draft: AppConfig;
  defs: StrmDefaultsConfig;
  allowlistText: string;
  onChange: (next: AppConfig) => void;
  onPatchDefs: (patch: Partial<StrmDefaultsConfig>) => void;
  onAllowlistTextChange: (raw: string) => void;
  onRestoreConfig: (parsed: AppConfig) => Promise<void>;
}

export function SystemSettingsSectionBody({
  section,
  draft,
  defs,
  allowlistText,
  onChange,
  onPatchDefs,
  onAllowlistTextChange,
  onRestoreConfig,
}: SystemSettingsSectionBodyProps) {
  return (
    <div key={section} className="min-w-0 animate-tab-enter">
      {section === 'auth' && <AuthSecuritySection draft={draft} onChange={onChange} />}

      {section === 'network' && (
        <NetworkProxySection
          draft={draft}
          allowlistText={allowlistText}
          onAllowlistTextChange={onAllowlistTextChange}
          onChange={onChange}
        />
      )}

      {section === 'webhook' && <WebhookWatchSection draft={draft} onChange={onChange} />}

      {section === 'defaults' && <SyncDefaultsSection defs={defs} onPatchDefs={onPatchDefs} />}

      {section === 'logging' && <LoggingPolicySection draft={draft} onChange={onChange} />}

      {section === 'update' && <SystemUpdateSection draft={draft} onChange={onChange} />}

      {section === 'backup' && (
        <BackupRestoreSection draft={draft} onRestoreConfig={onRestoreConfig} />
      )}
    </div>
  );
}
