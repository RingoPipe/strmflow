import { SaProvisionReceipt } from './accounts/SaProvisionReceipt';
import { SaAuthExecutionPanel } from './accounts/sa-provision/SaAuthExecutionPanel';
import { SaProvisionToolbar } from './accounts/sa-provision/SaProvisionToolbar';
import { SaSourceConfigPanel } from './accounts/sa-provision/SaSourceConfigPanel';
import {
  useSaAutoProvision,
  type SaAutoProvisionTabProps,
} from './accounts/sa-provision/useSaAutoProvision';

export { CopySaEmailsBox } from './accounts/CopySaEmailsBox';
export {
  GCP_REQUIRED_APIS,
  GcpApiEnableCard,
  extractDisabledApiFromError,
  extractGcpProjectFromClientOrError,
  isGcpApiDisabledError,
} from './accounts/GcpApiEnableCard';

export type { SaAutoProvisionTabProps };

export function SaAutoProvisionTab(props: SaAutoProvisionTabProps) {
  const ctrl = useSaAutoProvision(props);

  return (
    <div className="space-y-4">
      <SaProvisionToolbar
        clientId={ctrl.selectedGcpAccount?.client_id || ''}
        highlightOrgGroup={ctrl.authMode === 'org_group'}
        gcpApiError={ctrl.gcpApiError}
        showHostApiLinks={ctrl.showHostApiLinks}
        onToggleHostApiLinks={() => ctrl.setShowHostApiLinks((v) => !v)}
        onDismissHostApiLinks={() => ctrl.setShowHostApiLinks(false)}
        onOpenAddOAuth={props.onOpenAddOAuth}
      />

      <SaSourceConfigPanel
        ctrl={ctrl}
        pools={props.pools}
        onOpenAddOAuth={props.onOpenAddOAuth}
        notify={props.notify}
      />

      <SaAuthExecutionPanel ctrl={ctrl} notify={props.notify} />

      {ctrl.report && <SaProvisionReceipt report={ctrl.report} notify={props.notify} />}
    </div>
  );
}
