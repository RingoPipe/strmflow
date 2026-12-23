import type { AccountPool } from '../../../types/accounts';
import { GcpAccountSelectorRow } from './GcpAccountSelectorRow';
import { GcpTargetProjectRow } from './GcpTargetProjectRow';
import { SaCountRiskRow } from './SaCountRiskRow';
import { SaPoolSecurityRows } from './SaPoolSecurityRows';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface GcpProjectQuotaSectionProps {
  ctrl: SaAutoProvisionController;
  pools: AccountPool[];
  onOpenAddOAuth: (scopeMode: string) => void;
}

export function GcpProjectQuotaSection({
  ctrl,
  pools,
  onOpenAddOAuth,
}: GcpProjectQuotaSectionProps) {
  return (
    <div className="space-y-1">
      <GcpAccountSelectorRow ctrl={ctrl} onOpenAddOAuth={onOpenAddOAuth} />
      <GcpTargetProjectRow ctrl={ctrl} />
      <SaCountRiskRow ctrl={ctrl} />
      <SaPoolSecurityRows ctrl={ctrl} pools={pools} />
    </div>
  );
}
