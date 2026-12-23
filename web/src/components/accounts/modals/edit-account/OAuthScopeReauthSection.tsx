import type { DriveScopeChoice } from '../../oauthScopeHelpers';
import type { EditAccountBusyAction, EditingAccountState } from './editAccountTypes';
import { AdvancedReauthPanel } from './oauth-reauth/AdvancedReauthPanel';
import { OAuthScopeControls } from './oauth-reauth/OAuthScopeControls';
import { ReauthUrlPanel } from './oauth-reauth/ReauthUrlPanel';

interface OAuthScopeReauthSectionProps {
  editingAcc: EditingAccountState;
  defaultRedirectUri?: string;
  editPermsChanged: boolean;
  hasNoOAuthScopes: boolean;
  busy: EditAccountBusyAction;
  onPatch: (patch: Partial<EditingAccountState>) => void;
  onSelectDriveScope: (scope: DriveScopeChoice) => void;
  onManualReauthExchange: () => void;
}

export function OAuthScopeReauthSection({
  editingAcc,
  defaultRedirectUri,
  editPermsChanged,
  hasNoOAuthScopes,
  busy,
  onPatch,
  onSelectDriveScope,
  onManualReauthExchange,
}: OAuthScopeReauthSectionProps) {
  return (
    <div className="mt-3 border-t border-border-default pt-3 space-y-3">
      <OAuthScopeControls
        driveScope={editingAcc.driveScope}
        gcpSaBuilder={editingAcc.gcpSaBuilder}
        orgGroupAdmin={editingAcc.orgGroupAdmin}
        editPermsChanged={editPermsChanged}
        hasNoOAuthScopes={hasNoOAuthScopes}
        onPatch={onPatch}
        onSelectDriveScope={onSelectDriveScope}
      />

      {editingAcc.reauthUrl && (
        <ReauthUrlPanel
          reauthUrl={editingAcc.reauthUrl}
          accountLabel={editingAcc.email || editingAcc.name}
        />
      )}

      <AdvancedReauthPanel
        showAdvancedReauth={editingAcc.showAdvancedReauth}
        reauthRedirectUri={editingAcc.reauthRedirectUri}
        reauthCallbackInput={editingAcc.reauthCallbackInput}
        defaultRedirectUri={defaultRedirectUri}
        busy={busy}
        onPatch={onPatch}
        onManualReauthExchange={onManualReauthExchange}
      />
    </div>
  );
}
