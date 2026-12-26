import type React from 'react';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { FmStorageMedium } from '../../../../types/filemanager';
import { isAbortError } from '../../../../api/client';
import { fileManagerApi } from '../../../../api/filemanager';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import { buildFmSearchRequest } from './helpers';
import type { FilePaneSearchMode, GlobalSearchResults } from './types';

export function useFilePaneGlobalSearch({
  activeMedium,
  currentPathRef,
  isMissingRoot,
  kindFilter,
  onResetSelection,
}: {
  activeMedium: FmStorageMedium | null;
  currentPathRef: React.MutableRefObject<string | undefined>;
  isMissingRoot: boolean;
  kindFilter: string;
  onResetSelection: () => void;
}) {
  const searchAbortRef = useRef<AbortController | null>(null);
  const [searchMode, setSearchMode] = useState<FilePaneSearchMode>('local');
  const [searchInput, setSearchInput] = useState('');
  const [globalResults, setGlobalResults] = useState<GlobalSearchResults | null>(null);
  const [searchingGlobal, setSearchingGlobal] = useState(false);

  const cancelGlobalSearch = useCallback(() => {
    searchAbortRef.current?.abort();
    searchAbortRef.current = null;
    setSearchingGlobal(false);
    setGlobalResults(null);
  }, []);

  const resetSearch = useCallback(() => {
    setSearchInput('');
    setSearchMode('local');
  }, []);

  useEffect(() => {
    return () => {
      searchAbortRef.current?.abort();
      searchAbortRef.current = null;
    };
  }, []);

  const handleGlobalSearch = useCallback(
    async (e?: React.FormEvent) => {
      if (e) e.preventDefault();
      if (!activeMedium || isMissingRoot) return;
      const q = searchInput.trim();
      if (!q) {
        cancelGlobalSearch();
        return;
      }
      searchAbortRef.current?.abort();
      const ctrl = new AbortController();
      searchAbortRef.current = ctrl;
      setSearchingGlobal(true);
      onResetSelection();
      try {
        const res = await fileManagerApi.fmSearch(
          buildFmSearchRequest({
            medium: activeMedium,
            currentPath: currentPathRef.current,
            query: q,
            kindFilter,
          }),
          { signal: ctrl.signal }
        );
        if (searchAbortRef.current !== ctrl || ctrl.signal.aborted) return;
        setGlobalResults({
          query: res.query,
          truncated: res.truncated,
          entries: res.entries,
        });
      } catch (err: unknown) {
        if (isAbortError(err) || ctrl.signal.aborted) return;
        if (searchAbortRef.current === ctrl) {
          notify('error', getErrorMessage(err, '全局搜索失败'));
        }
      } finally {
        if (searchAbortRef.current === ctrl && !ctrl.signal.aborted) {
          setSearchingGlobal(false);
        }
      }
    },
    [
      activeMedium,
      cancelGlobalSearch,
      currentPathRef,
      isMissingRoot,
      kindFilter,
      onResetSelection,
      searchInput,
    ]
  );

  return {
    searchMode,
    setSearchMode,
    searchInput,
    setSearchInput,
    globalResults,
    setGlobalResults,
    searchingGlobal,
    cancelGlobalSearch,
    resetSearch,
    handleGlobalSearch,
  };
}
