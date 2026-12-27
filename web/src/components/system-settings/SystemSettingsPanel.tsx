import { Save } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import { useAppConfig } from '../../stores/appDomainsStore';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { PageHeader } from '../ui/PageHeader';
import { Panel } from '../ui/Layout';
import { btnPrimaryCls } from '../ui/styles';
import { SystemSettingsNav } from './SystemSettingsNav';
import { SystemSettingsSectionBody } from './SystemSettingsSectionBody';
import { useSystemSettingsPanel } from './useSystemSettingsPanel';

export function SystemSettingsPanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <SystemSettingsPanelContent config={config} />;
}

function SystemSettingsPanelContent({ config }: { config: AppConfig }) {
  const {
    sec,
    setSec,
    activeSectionLabel,
    draft,
    setDraft,
    allowlistText,
    isDirty,
    saving,
    statusAnnouncement,
    sectionDirty,
    defs,
    setDefs,
    handleAllowlistTextChange,
    handleSave,
    handleDiscard,
    handleRestoreConfig,
  } = useSystemSettingsPanel(config);

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-4">
      <PageHeader
        title="系统设置"
        description="界面外观、登录鉴权、网络代理、默认同步策略与系统版本更新"
      />
      <div className="grid grid-cols-1 lg:grid-cols-[210px_1fr] gap-4 lg:gap-5 items-start min-w-0">
        <SystemSettingsNav
          activeSection={sec}
          sectionDirty={sectionDirty}
          onSelectSection={setSec}
        />

        <Panel
          title={activeSectionLabel ?? '系统设置'}
          right={
            sec !== 'backup' ? (
              <button
                type="button"
                disabled={saving || !isDirty}
                aria-busy={saving || undefined}
                onClick={handleSave}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" aria-hidden="true" />{' '}
                {saving ? '保存中...' : '保存当前设置'}
              </button>
            ) : undefined
          }
        >
          <SystemSettingsSectionBody
            section={sec}
            draft={draft}
            defs={defs}
            allowlistText={allowlistText}
            onChange={setDraft}
            onPatchDefs={setDefs}
            onAllowlistTextChange={handleAllowlistTextChange}
            onRestoreConfig={handleRestoreConfig}
          />
        </Panel>
      </div>

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={handleDiscard}
        onSave={handleSave}
        saveLabel="保存当前设置"
      />

      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only !mt-0">
        {statusAnnouncement}
      </div>
    </div>
  );
}
