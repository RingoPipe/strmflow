import { useDeferredValue, useMemo, useRef, useState } from 'react';
import type { FmEntry, FmListResp } from '../../../../types/filemanager';
import type { SortKey } from '../../fileManagerTypes';
import { countFmEntries, filterAndSortFmEntries } from '../filePaneEntries';

export interface UseFilePaneEntriesViewParams {
  globalResults: { query: string; truncated: boolean; entries: FmEntry[] } | null;
  listing: FmListResp | null;
  searchMode: 'local' | 'global';
  searchInput: string;
  kindFilter: string;
}

export function useFilePaneEntriesView({
  globalResults,
  listing,
  searchMode,
  searchInput,
  kindFilter,
}: UseFilePaneEntriesViewParams) {
  const [sortKey, setSortKey] = useState<SortKey>('name');
  const [sortAsc, setSortAsc] = useState(true);

  const deferredSearchInput = useDeferredValue(searchInput);

  const displayedEntries = useMemo(() => {
    const raw = globalResults ? globalResults.entries : listing?.entries || [];
    const localQuery =
      !globalResults && searchMode === 'local' ? deferredSearchInput.trim().toLowerCase() : '';
    return filterAndSortFmEntries(raw, { kindFilter, localQuery, sortKey, sortAsc });
  }, [globalResults, listing, searchMode, deferredSearchInput, kindFilter, sortKey, sortAsc]);

  const displayedEntriesRef = useRef<FmEntry[]>(displayedEntries);
  displayedEntriesRef.current = displayedEntries;

  const entryCounts = useMemo(() => countFmEntries(displayedEntries), [displayedEntries]);

  const toggleSort = (key: SortKey) => {
    if (sortKey === key) setSortAsc(!sortAsc);
    else {
      setSortKey(key);
      setSortAsc(key === 'name');
    }
  };

  return {
    sortKey,
    sortAsc,
    toggleSort,
    deferredSearchInput,
    displayedEntries,
    displayedEntriesRef,
    entryCounts,
  };
}
