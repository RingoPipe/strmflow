import type { ReactNode } from 'react';
import { SaAuthContext, type SaAuthContextValue } from './saAuthContext';

export function SaAuthProvider({
  value,
  children,
}: {
  value: SaAuthContextValue;
  children: ReactNode;
}) {
  return <SaAuthContext.Provider value={value}>{children}</SaAuthContext.Provider>;
}
