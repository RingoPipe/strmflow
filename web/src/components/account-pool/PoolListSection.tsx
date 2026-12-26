import type { AccountPoolsController } from './useAccountPools';
import { PoolCard } from './pool-list/PoolCard';
import { PoolListEmptyState } from './pool-list/PoolListEmptyState';

export function PoolListSection({ ctrl }: { ctrl: AccountPoolsController }) {
  const { pools, openNewPool } = ctrl;

  if (pools.length === 0) {
    return <PoolListEmptyState onCreatePool={openNewPool} />;
  }

  return (
    <div className="space-y-4">
      {pools.map((pool) => (
        <PoolCard key={pool.id} pool={pool} ctrl={ctrl} />
      ))}
    </div>
  );
}
