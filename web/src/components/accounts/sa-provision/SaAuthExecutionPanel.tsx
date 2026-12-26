import { Loader2, Play } from 'lucide-react';
import { Panel } from '../../ui/Layout';
import { btnPrimaryCls } from '../../ui/styles';
import { SaAuthModeConfigurator, type SaAuthFormValue } from '../SaAuthModeConfigurator';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface SaAuthExecutionPanelProps {
  ctrl: SaAutoProvisionController;
}

export function SaAuthExecutionPanel({ ctrl }: SaAuthExecutionPanelProps) {
  const authFormValue: SaAuthFormValue = {
    authMode: ctrl.authMode,
    orgGroupAccountId: ctrl.orgGroupAccountId,
    groupEmail: ctrl.groupEmail,
    groupName: ctrl.groupName,
    createGroupIfMissing: ctrl.createGroupIfMissing,
    driveAdminAccountId: ctrl.driveAdminAccountId,
    driveRole: ctrl.driveRole,
    selectedDriveIds: ctrl.selectedDriveIds,
  };

  const handleAuthFormChange = (patch: Partial<SaAuthFormValue>) => {
    if (patch.authMode !== undefined) ctrl.setAuthMode(patch.authMode);
    if (patch.orgGroupAccountId !== undefined) ctrl.setOrgGroupAccountId(patch.orgGroupAccountId);
    if (patch.groupEmail !== undefined) ctrl.setGroupEmail(patch.groupEmail);
    if (patch.groupName !== undefined) ctrl.setGroupName(patch.groupName);
    if (patch.createGroupIfMissing !== undefined) {
      ctrl.setCreateGroupIfMissing(patch.createGroupIfMissing);
    }
    if (patch.driveAdminAccountId !== undefined) {
      ctrl.setDriveAdminAccountId(patch.driveAdminAccountId);
    }
    if (patch.driveRole !== undefined) ctrl.setDriveRole(patch.driveRole);
    if (patch.selectedDriveIds !== undefined) ctrl.setSelectedDriveIds(patch.selectedDriveIds);
  };

  return (
    <Panel title="共享盘授权方式">
      <div className="space-y-4">
        <SaAuthModeConfigurator
          variant="wizard"
          oauthAccounts={ctrl.oauthAccounts}
          teamDrives={ctrl.teamDrives}
          value={authFormValue}
          onChange={handleAuthFormChange}
          fallbackFreeGroupScanAccountId={ctrl.gcpAccountId}
          checkPoolId={
            ctrl.sourceMode === 'existing_pool'
              ? ctrl.existingPoolId
              : ctrl.targetPoolId || undefined
          }
          fieldErrors={ctrl.fieldErrors}
        />

        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <span className="text-xs text-ink-muted">
            采用官方 API 节流执行，可在右上角任务抽屉随时暂停或停止。
          </span>
          <button
            type="button"
            disabled={ctrl.running}
            aria-busy={ctrl.running || undefined}
            onClick={() => void ctrl.handleRun()}
            className={`${btnPrimaryCls} max-w-full whitespace-normal text-center leading-snug py-2 h-auto`}
          >
            {ctrl.running ? (
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
            ) : (
              <Play className="h-4 w-4" aria-hidden="true" />
            )}
            {ctrl.runButtonLabel}
          </button>
        </div>
      </div>
    </Panel>
  );
}
