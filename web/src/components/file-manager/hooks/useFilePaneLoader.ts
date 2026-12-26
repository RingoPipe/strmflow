import { useRef } from 'react';
import { isMissingLocalRoot } from './file-pane-loader/helpers';
import type { UseFilePaneLoaderParams } from './file-pane-loader/types';
import { useFilePaneDirectoryLoader } from './file-pane-loader/useFilePaneDirectoryLoader';
import { useFilePaneGlobalSearch } from './file-pane-loader/useFilePaneGlobalSearch';

export function useFilePaneLoader({
  activeMedium,
  reloadSignal,
  kindFilter,
  onLocationChange,
  onMediaChanged,
  onResetSelection,
}: UseFilePaneLoaderParams) {
  const isMissingRoot = isMissingLocalRoot(activeMedium);
  const currentPathRef = useRef<string | undefined>(undefined);

  const search = useFilePaneGlobalSearch({
    activeMedium,
    currentPathRef,
    isMissingRoot,
    kindFilter,
    onResetSelection,
  });

  const directory = useFilePaneDirectoryLoader({
    activeMedium,
    reloadSignal,
    onLocationChange,
    onMediaChanged,
    onResetSelection,
    onCancelGlobalSearch: search.cancelGlobalSearch,
    onResetSearch: search.resetSearch,
  });

  currentPathRef.current = directory.listing?.current_path;

  return {
    listing: directory.listing,
    loading: directory.loading,
    error: directory.error,
    isMissingRoot,
    initializingRoot: directory.initializingRoot,
    liveMode: directory.liveMode,
    setLiveMode: directory.setLiveMode,
    searchMode: search.searchMode,
    setSearchMode: search.setSearchMode,
    searchInput: search.searchInput,
    setSearchInput: search.setSearchInput,
    globalResults: search.globalResults,
    setGlobalResults: search.setGlobalResults,
    searchingGlobal: search.searchingGlobal,
    cancelGlobalSearch: search.cancelGlobalSearch,
    pathDraft: directory.pathDraft,
    setPathDraft: directory.setPathDraft,
    loadDirectory: directory.loadDirectory,
    refreshCurrent: directory.refreshCurrent,
    handleInitMissingRoot: directory.handleInitMissingRoot,
    handleGlobalSearch: search.handleGlobalSearch,
  };
}
