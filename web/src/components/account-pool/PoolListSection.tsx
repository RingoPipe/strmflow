import type { AccountPoolsController } from './useAccountPools';
import { PoolCard } from './pool-list/PoolCard';
import { PoolListEmptyState } from './pool-list/PoolListEmptyState';

export function PoolListSection({ ctrl, id }: { ctrl: AccountPoolsController; id?: string }) {
  const { pools, openNewPool } = ctrl;

  if (pools.length === 0) {
    return <PoolListEmptyState onCreatePool={openNewPool} />;
  }

  return (
    <div id={id} className="space-y-4">
      {pools.map((pool) => (
        <PoolCard key={pool.id} pool={pool} ctrl={ctrl} />
      ))}
    </div>
  );
}
