import type { AccountPool, GoogleAccount } from '../../../../types/accounts';
import type { DriveRecord } from '../../../../types/drives';

export interface SaAutoProvisionTabProps {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  onOpenAddOAuth: (scopeMode: string) => void;
}
