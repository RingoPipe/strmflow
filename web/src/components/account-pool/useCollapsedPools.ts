import { useState } from 'react';
import type { AccountPool } from '../../types/accounts';
import { readCollapsedPoolsStorage, writeCollapsedPoolsStorage } from './accountPoolHelpers';

export function useCollapsedPools(pools: AccountPool[]) {
  const [collapsedPools, setCollapsedPools] =
    useState<Record<string, boolean>>(readCollapsedPoolsStorage);

  const updateCollapsedPools = (
    updater: (prev: Record<string, boolean>) => Record<string, boolean>
  ) => {
    setCollapsedPools((prev) => {
      const next = updater(prev);
      writeCollapsedPoolsStorage(next);
      return next;
    });
  };

  const togglePoolCollapsed = (poolId: string) => {
    updateCollapsedPools((prev) => ({ ...prev, [poolId]: !prev[poolId] }));
  };

  const expandPool = (poolId: string) => {
    updateCollapsedPools((prev) => (prev[poolId] ? { ...prev, [poolId]: false } : prev));
  };

  const allCollapsed = pools.length > 0 && pools.every((p) => Boolean(collapsedPools[p.id]));
  const toggleAllPoolsCollapsed = () => {
    const nextVal = !allCollapsed;
    updateCollapsedPools((prev) => {
      const next = { ...prev };
      pools.forEach((p) => {
        next[p.id] = nextVal;
      });
      return next;
    });
  };

  return {
    collapsedPools,
    togglePoolCollapsed,
    expandPool,
    allCollapsed,
    toggleAllPoolsCollapsed,
  };
}
