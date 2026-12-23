import { AccountLifecycleModals } from './modals/AccountLifecycleModals';
import { AccountMaintenanceModals } from './modals/AccountMaintenanceModals';
import type { OAuthStudioModalsProps } from './modals/types';

export type {
  OAuthStudioModalsActions,
  OAuthStudioModalsDomain,
  OAuthStudioModalsProps,
  OAuthStudioModalsState,
} from './modals/types';

export function OAuthStudioModals({ domain, modalState, actions }: OAuthStudioModalsProps) {
  return (
    <>
      <AccountLifecycleModals domain={domain} modalState={modalState} actions={actions} />
      <AccountMaintenanceModals domain={domain} modalState={modalState} actions={actions} />
    </>
  );
}
