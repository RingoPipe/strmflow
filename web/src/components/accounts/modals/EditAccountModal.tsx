import { Modal } from '../../UiPrimitives';
import { AccountCredentialsSection } from './edit-account/AccountCredentialsSection';
import { EditAccountFooter } from './edit-account/EditAccountFooter';
import { OAuthScopeReauthSection } from './edit-account/OAuthScopeReauthSection';
import { SharedDriveRolesSection } from './edit-account/SharedDriveRolesSection';
import type { EditAccountModalProps } from './edit-account/editAccountTypes';
import { useEditAccountForm } from './edit-account/useEditAccountForm';

export type { EditAccountModalProps } from './edit-account/editAccountTypes';

export function EditAccountModal(props: EditAccountModalProps) {
  const {
    oauthAccounts,
    sharedDrives,
    driveRoleMap,
    busy,
    isBusy,
    isDirty,
    submitError,
    fieldErrors,
    editingAcc,
    editPermsChanged,
    hasNoOAuthScopes,
    patchEditingAcc,
    handleSelectDriveScope,
    handleToggleDriveSelection,
    handleSelectAllDrives,
    handleClearSelectedDrives,
    handleSaveEdit,
    handleSaveAndGenerateReauth,
    handleManualReauthExchange,
    handleApplyDriveRoles,
  } = useEditAccountForm(props);

  return (
    <Modal
      open={props.open ?? true}
      title={`编辑账号 - ${editingAcc.name}`}
      widthCls="max-w-2xl"
      dirty={isDirty}
      busy={isBusy}
      error={submitError || undefined}
      onClose={() => !isBusy && props.onClose()}
      footer={({ requestClose }) => (
        <EditAccountFooter
          authType={editingAcc.auth_type}
          reauthUrl={editingAcc.reauthUrl}
          editPermsChanged={editPermsChanged}
          busy={busy}
          isBusy={isBusy}
          onClose={requestClose}
          onSaveEdit={handleSaveEdit}
          onSaveAndGenerateReauth={handleSaveAndGenerateReauth}
        />
      )}
    >
      <div className="space-y-1">
        <AccountCredentialsSection
          editingAcc={editingAcc}
          fieldErrors={fieldErrors}
          onPatch={patchEditingAcc}
        />

        {editingAcc.auth_type === 'oauth' && (
          <OAuthScopeReauthSection
            editingAcc={editingAcc}
            defaultRedirectUri={props.defaultOAuthRedirectUri}
            editPermsChanged={editPermsChanged}
            hasNoOAuthScopes={hasNoOAuthScopes}
            busy={busy}
            onPatch={patchEditingAcc}
            onSelectDriveScope={handleSelectDriveScope}
            onManualReauthExchange={handleManualReauthExchange}
          />
        )}

        {sharedDrives.length > 0 && (
          <SharedDriveRolesSection
            editingAcc={editingAcc}
            oauthAccounts={oauthAccounts}
            sharedDrives={sharedDrives}
            driveRoleMap={driveRoleMap}
            busy={busy}
            onPatch={patchEditingAcc}
            onToggleDrive={handleToggleDriveSelection}
            onSelectAllDrives={handleSelectAllDrives}
            onClearSelectedDrives={handleClearSelectedDrives}
            onApplyDriveRoles={handleApplyDriveRoles}
          />
        )}
      </div>
    </Modal>
  );
}
