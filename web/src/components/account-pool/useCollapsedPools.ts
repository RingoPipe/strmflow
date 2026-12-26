import { useCallback, useRef, useState } from 'react';
import type { AccountPool } from '../../types/accounts';
import { readCollapsedPoolsStorage, writeCollapsedPoolsStorage } from './accountPoolHelpers';

export function useCollapsedPools(pools: AccountPool[]) {
  const [collapsedPools, setCollapsedPools] =
    useState<Record<string, boolean>>(readCollapsedPoolsStorage);
  const collapsedPoolsRef = useRef<Record<string, boolean>>(collapsedPools);
  collapsedPoolsRef.current = collapsedPools;

  const updateCollapsedPools = useCallback(
    (updater: (prev: Record<string, boolean>) => Record<string, boolean>) => {
      const prev = collapsedPoolsRef.current;
      const next = updater(prev);
      if (next === prev) return;
      collapsedPoolsRef.current = next;
      writeCollapsedPoolsStorage(next);
      setCollapsedPools(next);
    },
    []
  );

  const togglePoolCollapsed = useCallback(
    (poolId: string) => {
      updateCollapsedPools((prev) => ({ ...prev, [poolId]: !prev[poolId] }));
    },
    [updateCollapsedPools]
  );

  const expandPool = useCallback(
    (poolId: string) => {
      updateCollapsedPools((prev) => (prev[poolId] ? { ...prev, [poolId]: false } : prev));
    },
    [updateCollapsedPools]
  );

  const allCollapsed = pools.length > 0 && pools.every((p) => Boolean(collapsedPools[p.id]));
  const toggleAllPoolsCollapsed = useCallback(() => {
    if (pools.length === 0) return;
    const nextVal = !allCollapsed;
    updateCollapsedPools((prev) => {
      const next = { ...prev };
      pools.forEach((p) => {
        next[p.id] = nextVal;
      });
      return next;
    });
  }, [allCollapsed, pools, updateCollapsedPools]);

  return {
    collapsedPools,
    togglePoolCollapsed,
    expandPool,
    allCollapsed,
    toggleAllPoolsCollapsed,
  };
}
