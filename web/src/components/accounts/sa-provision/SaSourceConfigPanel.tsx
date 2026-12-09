import type { AccountPool } from '../../../types';
import { Panel } from '../../UiPrimitives';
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
      title="步骤 1 · SA 来源配置"
      right={
        <div className="inline-flex rounded-lg border border-slate-200 dark:border-zinc-700 bg-slate-100/80 dark:bg-zinc-900 p-0.5 text-xs">
          <button
            type="button"
            onClick={() => ctrl.setSourceMode('generate')}
            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
              ctrl.sourceMode === 'generate'
                ? 'bg-white dark:bg-zinc-800 text-indigo-600 dark:text-indigo-400 shadow-xs'
                : 'text-slate-600 dark:text-zinc-400'
            }`}
          >
            自动新建 SA
          </button>
          <button
            type="button"
            onClick={() => ctrl.setSourceMode('existing_pool')}
            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
              ctrl.sourceMode === 'existing_pool'
                ? 'bg-white dark:bg-zinc-800 text-indigo-600 dark:text-indigo-400 shadow-xs'
                : 'text-slate-600 dark:text-zinc-400'
            }`}
          >
            使用已有号池 ({pools.length})
          </button>
        </div>
      }
    >
      {ctrl.sourceMode === 'generate' ? (
        <GcpProjectQuotaSection ctrl={ctrl} pools={pools} onOpenAddOAuth={onOpenAddOAuth} />
      ) : (
        <ExistingPoolSourceSection
          pools={pools}
          existingPoolId={ctrl.existingPoolId}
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
