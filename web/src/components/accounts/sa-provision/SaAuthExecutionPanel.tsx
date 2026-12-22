import { Loader2, Play } from 'lucide-react';
import { Panel } from '../../ui/Layout';
import { btnPrimaryCls } from '../../ui/styles';
import { SaAuthModeConfigurator } from '../SaAuthModeConfigurator';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface SaAuthExecutionPanelProps {
  ctrl: SaAutoProvisionController;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function SaAuthExecutionPanel({ ctrl, notify }: SaAuthExecutionPanelProps) {
  return (
    <Panel title="共享盘授权方式">
      <div className="space-y-4">
        <SaAuthModeConfigurator
          variant="wizard"
          oauthAccounts={ctrl.oauthAccounts}
          teamDrives={ctrl.teamDrives}
          authMode={ctrl.authMode}
          onAuthModeChange={ctrl.setAuthMode}
          orgGroupAccountId={ctrl.orgGroupAccountId}
          onOrgGroupAccountIdChange={ctrl.setOrgGroupAccountId}
          groupEmail={ctrl.groupEmail}
          onGroupEmailChange={ctrl.setGroupEmail}
          groupName={ctrl.groupName}
          onGroupNameChange={ctrl.setGroupName}
          createGroupIfMissing={ctrl.createGroupIfMissing}
          onCreateGroupIfMissingChange={ctrl.setCreateGroupIfMissing}
          driveAdminAccountId={ctrl.driveAdminAccountId}
          onDriveAdminAccountIdChange={ctrl.setDriveAdminAccountId}
          driveRole={ctrl.driveRole}
          onDriveRoleChange={ctrl.setDriveRole}
          selectedDriveIds={ctrl.selectedDriveIds}
          onSelectedDriveIdsChange={ctrl.setSelectedDriveIds}
          fallbackFreeGroupScanAccountId={ctrl.gcpAccountId}
          checkPoolId={
            ctrl.sourceMode === 'existing_pool'
              ? ctrl.existingPoolId
              : ctrl.targetPoolId || undefined
          }
          fieldErrors={ctrl.fieldErrors}
          notify={notify}
        />

        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <span className="text-xs text-ink-muted">
            采用官方 API 节流执行，可在右上角任务抽屉随时暂停或停止。
          </span>
          <button
            type="button"
            disabled={ctrl.running}
            onClick={() => void ctrl.handleRun()}
            className={`${btnPrimaryCls} max-w-full whitespace-normal text-center leading-snug py-2 h-auto`}
          >
            {ctrl.running ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Play className="h-4 w-4" />
            )}
            {ctrl.runButtonLabel}
          </button>
        </div>
      </div>
    </Panel>
  );
}
