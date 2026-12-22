import { AuthModeSelector } from './sa-auth/AuthModeSelector';
import { DriveAuthorizationSection } from './sa-auth/DriveAuthorizationSection';
import { FreeGroupAuthSection } from './sa-auth/FreeGroupAuthSection';
import { OrgGroupAuthSection } from './sa-auth/OrgGroupAuthSection';
import { useSaAuthModeState } from './sa-auth/useSaAuthModeState';
import type { SaAuthModeConfiguratorProps, SaDriveRoleOption } from './sa-auth/types';

export type { SaAuthModeConfiguratorProps, SaDriveRoleOption };

export function SaAuthModeConfigurator(props: SaAuthModeConfiguratorProps) {
  const {
    variant,
    oauthAccounts,
    teamDrives,
    authMode,
    onAuthModeChange,
    orgGroupAccountId,
    onOrgGroupAccountIdChange,
    groupEmail,
    onGroupEmailChange,
    groupName = 'StrmFlow SA Pool',
    onGroupNameChange,
    createGroupIfMissing = true,
    onCreateGroupIfMissingChange,
    driveAdminAccountId,
    onDriveAdminAccountIdChange,
    driveRole,
    onDriveRoleChange,
    selectedDriveIds,
    fieldErrors = {},
  } = props;

  const state = useSaAuthModeState(props);
  const showDriveSection = !state.isWizard || authMode !== 'generate_only';

  return (
    <>
      <AuthModeSelector variant={variant} authMode={authMode} onAuthModeChange={onAuthModeChange} />

      {authMode === 'org_group' && (
        <OrgGroupAuthSection
          variant={variant}
          oauthAccounts={oauthAccounts}
          orgGroupAccountId={orgGroupAccountId}
          onOrgGroupAccountIdChange={onOrgGroupAccountIdChange}
          groupEmail={groupEmail}
          onGroupEmailChange={onGroupEmailChange}
          trimmedGroupEmail={state.freeGroupInfo.trimmed}
          groupName={groupName}
          onGroupNameChange={onGroupNameChange}
          createGroupIfMissing={createGroupIfMissing}
          onCreateGroupIfMissingChange={onCreateGroupIfMissingChange}
          orgGroups={state.orgGroups}
          loadingOrgGroups={state.loadingOrgGroups}
          onClearOrgGroups={state.clearOrgGroups}
          onLoadOrgGroups={state.handleLoadOrgGroups}
          fieldErrors={fieldErrors}
        />
      )}

      {authMode === 'free_group' && (
        <FreeGroupAuthSection
          variant={variant}
          groupEmail={groupEmail}
          onGroupEmailChange={onGroupEmailChange}
          freeGroupInfo={state.freeGroupInfo}
          freeGroups={state.freeGroups}
          loadingFreeGroups={state.loadingFreeGroups}
          scanAdminId={state.scanAdminId}
          onScanFreeGroups={state.handleLoadFreeGroups}
        />
      )}

      {showDriveSection && (
        <DriveAuthorizationSection
          variant={variant}
          authMode={authMode}
          oauthAccounts={oauthAccounts}
          teamDrives={teamDrives}
          driveAdminAccountId={driveAdminAccountId}
          onDriveAdminAccountIdChange={onDriveAdminAccountIdChange}
          driveRole={driveRole}
          onDriveRoleChange={onDriveRoleChange}
          selectedDriveIds={selectedDriveIds}
          onToggleDrive={state.toggleDrive}
          driveCheckMap={state.driveCheckMap}
          checkingDrives={state.checkingDrives}
          onCheckDrives={state.handleCheckDrives}
          onClearDriveChecks={state.clearDriveChecks}
          fieldErrors={fieldErrors}
        />
      )}
    </>
  );
}
