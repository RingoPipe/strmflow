import type { GoogleAccount } from '../../../../types/accounts';
import type { OAuthAppDraft } from '../../../../types/config';
import { GcpApiEnableCard } from '../../GcpApiEnableCard';
import type { OAuthPermSelection } from '../../oauthScopeHelpers';
import { OAuthScopeSelector } from './OAuthScopeSelector';
import { OAuthAuthorizationActions } from './oauth-tab/OAuthAuthorizationActions';
import { OAuthCredentialsFields } from './oauth-tab/OAuthCredentialsFields';
import { OAuthRedirectUriField } from './oauth-tab/OAuthRedirectUriField';
import type { AddAccountBusyState } from './types';

interface OAuthTabPanelProps {
  oauthAccounts: GoogleAccount[];
  defaultOAuthRedirectUri?: string;
  draft: OAuthAppDraft;
  onDraftChange: (next: OAuthAppDraft) => void;
  perms: OAuthPermSelection;
  onPermsChange: (next: OAuthPermSelection) => void;
  callbackUrlInput: string;
  onCallbackUrlChange: (value: string) => void;
  fieldErrors?: Partial<
    Record<'client_id' | 'client_secret' | 'redirect_uri' | 'callbackUrlInput', string>
  >;
  busy: AddAccountBusyState;
  isBusy: boolean;
  onOpenOAuth: () => void;
  onExchangeCode: () => void;
}

export function OAuthTabPanel({
  oauthAccounts,
  defaultOAuthRedirectUri,
  draft,
  onDraftChange,
  perms,
  onPermsChange,
  callbackUrlInput,
  onCallbackUrlChange,
  fieldErrors = {},
  busy,
  isBusy,
  onOpenOAuth,
  onExchangeCode,
}: OAuthTabPanelProps) {
  return (
    <form
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
      }}
      className="space-y-1"
    >
      <OAuthCredentialsFields
        oauthAccounts={oauthAccounts}
        draft={draft}
        onDraftChange={onDraftChange}
        clientIdError={fieldErrors.client_id}
        clientSecretError={fieldErrors.client_secret}
      />
      <OAuthRedirectUriField
        redirectUri={draft.redirect_uri}
        defaultOAuthRedirectUri={defaultOAuthRedirectUri}
        error={fieldErrors.redirect_uri}
        onChange={(redirect_uri) => onDraftChange({ ...draft, redirect_uri })}
      />
      <OAuthScopeSelector perms={perms} onChange={onPermsChange} />
      {(perms.gcpSaBuilder || perms.orgGroupAdmin) && (
        <GcpApiEnableCard
          mode="proactive"
          clientId={draft.client_id}
          highlightOrgGroup={draft.scope_mode === 'org_group_admin'}
        />
      )}
      <OAuthAuthorizationActions
        callbackUrlInput={callbackUrlInput}
        onCallbackUrlChange={onCallbackUrlChange}
        callbackUrlError={fieldErrors.callbackUrlInput}
        busy={busy}
        isBusy={isBusy}
        onOpenOAuth={onOpenOAuth}
        onExchangeCode={onExchangeCode}
      />
    </form>
  );
}
