import { KeyRound, Loader2 } from 'lucide-react';
import type { GoogleAccount, SaProvisionRunReport } from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';
import { btnPrimaryCls } from '../../../ui/styles';
import { SaAuthModeConfigurator, type SaAuthFormValue } from '../../SaAuthModeConfigurator';
import type { PoolGrantFieldErrors } from './poolGrantHelpers';
import { PoolGrantReportCard } from './PoolGrantReportCard';

export function PoolGrantTab({
  oauthAccounts,
  teamDrives,
  formValue,
  fieldErrors,
  busy,
  grantBusy,
  authRunReport,
  onFormChange,
  onSubmit,
}: {
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  formValue: SaAuthFormValue;
  fieldErrors: PoolGrantFieldErrors;
  busy: boolean;
  grantBusy: boolean;
  authRunReport: SaProvisionRunReport | null;
  onFormChange: (patch: Partial<SaAuthFormValue>) => void;
  onSubmit: () => void;
}) {
  return (
    <div className="space-y-3">
      <SaAuthModeConfigurator
        variant="pool_modal"
        oauthAccounts={oauthAccounts}
        teamDrives={teamDrives}
        value={formValue}
        onChange={onFormChange}
        fieldErrors={fieldErrors}
      />

      <div className="flex justify-end pt-1">
        <button
          type="button"
          disabled={busy}
          aria-busy={grantBusy || undefined}
          onClick={onSubmit}
          className={btnPrimaryCls}
        >
          {grantBusy ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          执行授权
        </button>
      </div>

      {authRunReport && (
        <PoolGrantReportCard report={authRunReport} authMode={formValue.authMode} />
      )}
    </div>
  );
}
