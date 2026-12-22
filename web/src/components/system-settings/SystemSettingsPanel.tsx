import { useEffect, useMemo, useRef, useState } from 'react';
import { Save } from 'lucide-react';
import type { AppConfig, StrmDefaultsConfig } from '../../types/config';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { saveAppConfig, useAppConfig } from '../../stores/appDomainsStore';
import { setBrandIcon } from '../../stores/brandIconStore';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { notify } from '../../stores/toastStore';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { PageHeader } from '../ui/PageHeader';
import { Panel } from '../ui/Layout';
import { btnPrimaryCls } from '../ui/styles';
import { getErrorMessage } from '../../utils/error';
import { AuthSecuritySection } from './AuthSecuritySection';
import { BackupRestoreSection } from './BackupRestoreSection';
import { LoggingPolicySection } from './LoggingPolicySection';
import { NetworkProxySection } from './NetworkProxySection';
import { SyncDefaultsSection } from './SyncDefaultsSection';
import { SystemUpdateSection } from './SystemUpdateSection';
import { WebhookWatchSection } from './WebhookWatchSection';
import {
  computeSectionDirty,
  formatOutboundAllowlist,
  normalizeSystemConfig,
  parseOutboundAllowlist,
} from './systemSettingsHelpers';
import { DEFAULT_STRM_DEFS, SETTINGS_SECTIONS, type SettingsSection } from './systemSettingsTypes';

export function SystemSettingsPanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <SystemSettingsPanelContent config={config} />;
}

function SystemSettingsPanelContent({ config }: { config: AppConfig }) {
  const [sec, setSec] = useState<SettingsSection>('auth');
  const [allowlistText, setAllowlistText] = useState<string>(() =>
    formatOutboundAllowlist(config.server.outbound_allowlist)
  );
  const { draft, setDraft, isDirty, reset, runSave } = useConfigDraft(config, {
    select: normalizeSystemConfig,
    onSync: (synced) => {
      setAllowlistText(formatOutboundAllowlist(synced.server.outbound_allowlist));
    },
  });
  const [saving, setSaving] = useState(false);
  const savedBrandIconRef = useRef(config.server.brand_icon);
  savedBrandIconRef.current = config.server.brand_icon;

  useSubPageTitle(SETTINGS_SECTIONS.find((s) => s.key === sec)?.label ?? null);
  useUnsavedChangesGuard(isDirty, { label: '系统设置' });

  useEffect(() => {
    return () => {
      setBrandIcon(savedBrandIconRef.current, { persistLocal: false });
    };
  }, []);

  useEffect(() => {
    const handler = (ev: Event) => {
      const detail = (ev as CustomEvent<SettingsSection>).detail;
      if (SETTINGS_SECTIONS.some((s) => s.key === detail)) {
        setSec(detail);
      }
    };
    window.addEventListener('strmflow:open-settings-section', handler);
    return () => window.removeEventListener('strmflow:open-settings-section', handler);
  }, []);

  const sectionDirty = useMemo(() => computeSectionDirty(config, draft), [config, draft]);

  const defs = draft.strm_defaults || DEFAULT_STRM_DEFS;
  const setDefs = (patch: Partial<StrmDefaultsConfig>) =>
    setDraft({ ...draft, strm_defaults: { ...defs, ...patch } });

  const handleAllowlistTextChange = (raw: string) => {
    setAllowlistText(raw);
    setDraft({
      ...draft,
      server: {
        ...draft.server,
        outbound_allowlist: parseOutboundAllowlist(raw),
      },
    });
  };

  const handleSave = async () => {
    if (!draft.auth.username.trim()) {
      notify('error', '管理员账号不能为空');
      return;
    }
    setSaving(true);
    try {
      await runSave(async () => {
        await saveAppConfig(draft);
      });
      setBrandIcon(draft.server.brand_icon);
      notify('success', '系统设置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const handleDiscard = () => {
    reset();
    setBrandIcon(config.server.brand_icon, { persistLocal: false });
  };

  const handleRestoreConfig = async (parsed: AppConfig) => {
    await runSave(async () => {
      await saveAppConfig(parsed, { restore: true });
    });
  };

  return (
    <div className="space-y-4">
      <PageHeader
        title="系统设置"
        description="界面外观、登录鉴权、网络代理、默认同步策略与系统版本更新"
      />
      <div className="grid grid-cols-1 lg:grid-cols-[210px_1fr] gap-4 lg:gap-5 items-start min-w-0">
        <nav
          aria-label="系统设置分组"
          className="rounded-lg border border-border-subtle bg-surface-sidebar p-1.5 flex lg:flex-col gap-1 lg:gap-0.5 overflow-x-auto lg:overflow-x-visible sf-no-scrollbar max-w-full"
        >
          {SETTINGS_SECTIONS.map((s) => (
            <button
              key={s.key}
              type="button"
              aria-current={sec === s.key ? 'page' : undefined}
              onClick={(e) => {
                setSec(s.key);
                e.currentTarget.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
              }}
              className={`relative shrink-0 lg:shrink lg:w-full flex items-center justify-between gap-2 text-left rounded-md px-3 py-2 min-h-[40px] lg:min-h-0 text-[13px] whitespace-nowrap transition-colors ${
                sec === s.key
                  ? 'bg-surface-card text-ink-primary font-semibold border border-border-subtle lg:sf-row-selected shadow-card lg:shadow-none'
                  : 'text-ink-muted border border-transparent hover:bg-surface-subtle hover:text-ink-primary font-medium'
              }`}
            >
              <span>{s.label}</span>
              {sectionDirty[s.key] && (
                <>
                  <span
                    aria-hidden="true"
                    title="该分组有未保存的修改"
                    className="h-2 w-2 rounded-full bg-indicator-warn ring-2 ring-indicator-warn/25 shrink-0"
                  />
                  <span className="sr-only">（有未保存的修改）</span>
                </>
              )}
            </button>
          ))}
        </nav>

        <Panel
          title={SETTINGS_SECTIONS.find((s) => s.key === sec)?.label ?? '系统设置'}
          right={
            sec !== 'backup' ? (
              <button
                type="button"
                disabled={saving || !isDirty}
                onClick={handleSave}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存当前设置'}
              </button>
            ) : undefined
          }
        >
          <div key={sec} className="min-w-0 animate-tab-enter">
            {sec === 'auth' && <AuthSecuritySection draft={draft} onChange={setDraft} />}

            {sec === 'network' && (
              <NetworkProxySection
                draft={draft}
                allowlistText={allowlistText}
                onAllowlistTextChange={handleAllowlistTextChange}
                onChange={setDraft}
              />
            )}

            {sec === 'webhook' && <WebhookWatchSection draft={draft} onChange={setDraft} />}

            {sec === 'defaults' && <SyncDefaultsSection defs={defs} onPatchDefs={setDefs} />}

            {sec === 'logging' && <LoggingPolicySection draft={draft} onChange={setDraft} />}

            {sec === 'update' && <SystemUpdateSection draft={draft} onChange={setDraft} />}

            {sec === 'backup' && (
              <BackupRestoreSection draft={draft} onRestoreConfig={handleRestoreConfig} />
            )}
          </div>
        </Panel>
      </div>

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={handleDiscard}
        onSave={handleSave}
        saveLabel="保存当前设置"
      />
    </div>
  );
}
