import type { AccountPool } from '../../../types';
import { Panel } from '../../ui/Layout';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { ExistingPoolSourceSection } from './ExistingPoolSourceSection';
import { GcpProjectQuotaSection } from './GcpProjectQuotaSection';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface SaSourceConfigPanelProps {
  ctrl: SaAutoProvisionController;
  pools: AccountPool[];
  onOpenAddOAuth: (scopeMode: string) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function SaSourceConfigPanel({
  ctrl,
  pools,
  onOpenAddOAuth,
  notify,
}: SaSourceConfigPanelProps) {
  return (
    <Panel
      title="SA 来源配置"
      right={
        <ToggleButtonGroup
          ariaLabel="SA 来源模式"
          className="inline-flex rounded-lg border border-border-default bg-surface-subtle/80 p-0.5 text-xs"
        >
          <ToggleButton
            pressed={ctrl.sourceMode === 'generate'}
            onClick={() => ctrl.setSourceMode('generate')}
            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
              ctrl.sourceMode === 'generate'
                ? 'bg-surface-card text-ink-primary shadow-card'
                : 'text-ink-muted'
            }`}
          >
            自动新建 SA
          </ToggleButton>
          <ToggleButton
            pressed={ctrl.sourceMode === 'existing_pool'}
            onClick={() => ctrl.setSourceMode('existing_pool')}
            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
              ctrl.sourceMode === 'existing_pool'
                ? 'bg-surface-card text-ink-primary shadow-card'
                : 'text-ink-muted'
            }`}
          >
            使用已有号池 ({pools.length})
          </ToggleButton>
        </ToggleButtonGroup>
      }
    >
      {ctrl.sourceMode === 'generate' ? (
        <GcpProjectQuotaSection ctrl={ctrl} pools={pools} onOpenAddOAuth={onOpenAddOAuth} />
      ) : (
        <ExistingPoolSourceSection
          pools={pools}
          existingPoolId={ctrl.existingPoolId}
          existingPoolError={ctrl.fieldErrors.existingPoolId}
          onExistingPoolChange={ctrl.handleExistingPoolChange}
          poolEmailsPreview={ctrl.poolEmailsPreview}
          loadingPoolEmails={ctrl.loadingPoolEmails}
          onLoadExistingPoolEmails={(pid) => void ctrl.handleLoadExistingPoolEmails(pid)}
          groupEmail={ctrl.groupEmail}
          notify={notify}
        />
      )}
    </Panel>
  );
}
