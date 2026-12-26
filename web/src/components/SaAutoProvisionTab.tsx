import { useCallback } from 'react';
import { LiveStatus } from './ui/Status';
import { SaProvisionReceipt } from './accounts/SaProvisionReceipt';
import { SaAuthExecutionPanel } from './accounts/sa-provision/SaAuthExecutionPanel';
import { formatSaProvisionReceiptSummary } from './accounts/sa-provision/saProvisionHelpers';
import { SaProvisionToolbar } from './accounts/sa-provision/SaProvisionToolbar';
import { SaSourceConfigPanel } from './accounts/sa-provision/SaSourceConfigPanel';
import {
  useSaAutoProvision,
  type SaAutoProvisionTabProps,
} from './accounts/sa-provision/useSaAutoProvision';

export { CopySaEmailsBox } from './accounts/CopySaEmailsBox';
export { GcpApiEnableCard } from './accounts/GcpApiEnableCard';

export type { SaAutoProvisionTabProps };

export function SaAutoProvisionTab(props: SaAutoProvisionTabProps) {
  const ctrl = useSaAutoProvision(props);
  const { setShowHostApiLinks } = ctrl;

  const handleToggleHostApiLinks = useCallback(() => {
    setShowHostApiLinks((v) => !v);
  }, [setShowHostApiLinks]);

  const handleDismissHostApiLinks = useCallback(() => {
    setShowHostApiLinks(false);
  }, [setShowHostApiLinks]);

  const isBusy = ctrl.running || ctrl.loadingProjects || ctrl.loadingPoolEmails;
  const liveStatusMessage = ctrl.running
    ? '正在执行 SA 签发与授权...'
    : formatSaProvisionReceiptSummary(ctrl.report);

  return (
    <div className="relative">
      <div className="space-y-4" aria-busy={isBusy || undefined}>
        <SaProvisionToolbar
          clientId={ctrl.selectedGcpAccount?.client_id || ''}
          highlightOrgGroup={ctrl.authMode === 'org_group'}
          gcpApiError={ctrl.gcpApiError}
          showHostApiLinks={ctrl.showHostApiLinks}
          onToggleHostApiLinks={handleToggleHostApiLinks}
          onDismissHostApiLinks={handleDismissHostApiLinks}
          onOpenAddOAuth={props.onOpenAddOAuth}
        />

        <SaSourceConfigPanel
          ctrl={ctrl}
          pools={props.pools}
          onOpenAddOAuth={props.onOpenAddOAuth}
        />

        <SaAuthExecutionPanel ctrl={ctrl} />

        {ctrl.report && <SaProvisionReceipt report={ctrl.report} />}
      </div>

      <LiveStatus visuallyHidden className="!mt-0" message={liveStatusMessage} />
    </div>
  );
}
