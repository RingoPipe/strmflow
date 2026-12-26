import type { AppConfig, UpdateConfig } from '../../types/config';
import { DEFAULT_UPDATE_CONFIG } from './systemSettingsTypes';
import { SystemUpdateSettingsForm } from './SystemUpdateSettingsForm';
import { SystemUpdateStatusCard } from './SystemUpdateStatusCard';
import { useSystemUpdate } from './useSystemUpdate';

interface SystemUpdateSectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

export function SystemUpdateSection({ draft, onChange }: SystemUpdateSectionProps) {
  const updateCfg = draft.update || DEFAULT_UPDATE_CONFIG;
  const {
    status,
    loading,
    checking,
    applying,
    restarting,
    confirmDrift,
    setConfirmDrift,
    handleCheck,
    handleApply,
    handleCopyCommand,
  } = useSystemUpdate(updateCfg.channel);

  const patchUpdate = (patch: Partial<UpdateConfig>) => {
    onChange({
      ...draft,
      update: { ...updateCfg, ...patch },
    });
  };

  return (
    <div className="space-y-5 max-w-2xl">
      <SystemUpdateStatusCard
        status={status}
        loading={loading}
        checking={checking}
        applying={applying}
        restarting={restarting}
        confirmDrift={confirmDrift}
        onCheck={handleCheck}
        onApply={handleApply}
        onCancelDrift={() => setConfirmDrift(false)}
        onCopyCommand={handleCopyCommand}
      />
      <SystemUpdateSettingsForm
        updateCfg={updateCfg}
        restarting={restarting}
        applying={applying}
        onPatchUpdate={patchUpdate}
      />
    </div>
  );
}
