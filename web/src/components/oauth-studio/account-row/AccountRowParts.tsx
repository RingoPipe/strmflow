import { RotateCcw } from 'lucide-react';
import type { AccountHealthSnapshot, GoogleAccount } from '../../../types/accounts';
import { HealthBadge } from '../../account-pool/HealthBadge';
import { hasGcpScope, hasOrgGroupScope } from '../../accounts/accountFilters';
import { IconButton } from '../../ui/IconButton';
import { MetaTag } from '../../ui/PrecisionPrimitives';
import { needsHealthReset } from './accountRowHelpers';

export function AccountCapabilitySummary({
  account,
  isSa,
}: {
  account: GoogleAccount;
  isSa: boolean;
}) {
  return (
    <>
      <span>{account.read_only_lock ? '只读' : '读写'}</span>
      <span aria-hidden="true" className="text-ink-subtle/60">
        ·
      </span>
      <span className="font-mono text-[11.5px] text-ink-muted">
        {account.qps_limit ? `${account.qps_limit} QPS` : '全局 QPS'}
      </span>
      {!isSa && hasGcpScope(account) && <MetaTag>GCP建号</MetaTag>}
      {!isSa && hasOrgGroupScope(account) && <MetaTag>组织群组</MetaTag>}
    </>
  );
}

export function AccountHealthStatus({
  account,
  health,
  driveNamesById,
  onResetHealth,
}: {
  account: GoogleAccount;
  health?: AccountHealthSnapshot;
  driveNamesById?: Map<string, string>;
  onResetHealth: (account: GoogleAccount) => Promise<void>;
}) {
  const needReset = needsHealthReset(health);

  return (
    <>
      <HealthBadge health={health} driveNamesById={driveNamesById} />
      {needReset && (
        <IconButton
          label="重置冷却/异常状态"
          onClick={() => {
            void onResetHealth(account);
          }}
          className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md text-ink-muted hover:text-ink-primary"
        >
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
        </IconButton>
      )}
    </>
  );
}
