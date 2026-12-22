import { createContext, useContext } from 'react';
import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import type { SaAuthModeState } from './useSaAuthModeState';
import type { SaAuthFieldErrors, SaAuthFormValue, SaAuthModeVariant } from './types';

export interface SaAuthContextValue {
  variant: SaAuthModeVariant;
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  value: SaAuthFormValue;
  onChange: (patch: Partial<SaAuthFormValue>) => void;
  fieldErrors: SaAuthFieldErrors;
  state: SaAuthModeState;
}

export const SaAuthContext = createContext<SaAuthContextValue | null>(null);

export function useSaAuthContext(): SaAuthContextValue {
  const ctx = useContext(SaAuthContext);
  if (!ctx) {
    throw new Error('useSaAuthContext must be used within SaAuthProvider');
  }
  return ctx;
}
