import { useMemo } from 'react';
import { AuthModeSelector } from './sa-auth/AuthModeSelector';
import { DriveAuthorizationSection } from './sa-auth/DriveAuthorizationSection';
import { FreeGroupAuthSection } from './sa-auth/FreeGroupAuthSection';
import { OrgGroupAuthSection } from './sa-auth/OrgGroupAuthSection';
import { SaAuthProvider } from './sa-auth/SaAuthProvider';
import { useSaAuthModeState } from './sa-auth/useSaAuthModeState';
import type {
  SaAuthFormValue,
  SaAuthModeConfiguratorProps,
  SaDriveRoleOption,
} from './sa-auth/types';

export type { SaAuthFormValue, SaAuthModeConfiguratorProps, SaDriveRoleOption };

export function SaAuthModeConfigurator(props: SaAuthModeConfiguratorProps) {
  const { variant, oauthAccounts, teamDrives, value, onChange, fieldErrors = {} } = props;

  const state = useSaAuthModeState(props);
  const showDriveSection = !state.isWizard || value.authMode !== 'generate_only';

  const ctxValue = useMemo(
    () => ({
      variant,
      oauthAccounts,
      teamDrives,
      value,
      onChange,
      fieldErrors,
      state,
    }),
    [variant, oauthAccounts, teamDrives, value, onChange, fieldErrors, state]
  );

  return (
    <SaAuthProvider value={ctxValue}>
      <AuthModeSelector />
      {value.authMode === 'org_group' && <OrgGroupAuthSection />}
      {value.authMode === 'free_group' && <FreeGroupAuthSection />}
      {showDriveSection && <DriveAuthorizationSection />}
    </SaAuthProvider>
  );
}
