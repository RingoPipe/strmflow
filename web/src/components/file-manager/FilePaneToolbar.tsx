import type { FilePaneController } from './hooks/useFilePaneState';
import { ToolbarActions } from './toolbar/ToolbarActions';
import { ToolbarBreadcrumbBar } from './toolbar/ToolbarBreadcrumbBar';
import { ToolbarGdriveAccountBar } from './toolbar/ToolbarGdriveAccountBar';
import { ToolbarRootSelector } from './toolbar/ToolbarRootSelector';
import { ToolbarSearchFilter } from './toolbar/ToolbarSearchFilter';
import { ToolbarStatusBanners } from './toolbar/ToolbarStatusBanners';

export function FilePaneToolbar({ ctrl }: { ctrl: FilePaneController }) {
  const {
    paneLabel,
    isActivePane,
    setSelectedMediumId,
    activeMedium,
    listing,
    loading,
    error,
    liveMode,
    setLiveMode,
    searchMode,
    setSearchMode,
    searchInput,
    setSearchInput,
    kindFilter,
    setKindFilter,
    globalResults,
    setGlobalResults,
    searchingGlobal,
    editingPath,
    setEditingPath,
    pathDraft,
    setPathDraft,
    setShowMkdir,
    setMkdirName,
    setShowCompareStrm,
    setShowLocalOrganize,
    busyAction,
    entryCounts,
    loadDirectory,
    refreshCurrent,
    handleGlobalSearch,
    readOnly,
    isGdrive,
    handleGoParent,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    localMedia,
    mountMedia,
    gdriveMedia,
    dropHighlight,
    setDropHighlight,
    handleDragOverTarget,
    handleDropOnTarget,
  } = ctrl;

  return (
    <>
      <ToolbarRootSelector
        paneLabel={paneLabel}
        isActivePane={isActivePane}
        isGdrive={isGdrive}
        readOnly={readOnly}
        activeMedium={activeMedium}
        localMedia={localMedia}
        mountMedia={mountMedia}
        gdriveMedia={gdriveMedia}
        listing={listing}
        loading={loading}
        liveMode={liveMode}
        onSelectMedium={setSelectedMediumId}
        onRemoveCustomRoot={() => void handleRemoveCustomRoot()}
        onLiveRefresh={() => void refreshCurrent(true)}
        onLiveModeChange={setLiveMode}
      />

      {isGdrive && activeMedium && (
        <ToolbarGdriveAccountBar
          activeMedium={activeMedium}
          listing={listing}
          readOnly={readOnly}
        />
      )}

      <ToolbarBreadcrumbBar
        paneLabel={paneLabel}
        isGdrive={isGdrive}
        listing={listing}
        loading={loading}
        editingPath={editingPath}
        pathDraft={pathDraft}
        dropTargetKey={dropHighlight?.targetKey ?? null}
        onGoParent={handleGoParent}
        onEditingPathChange={setEditingPath}
        onToggleEditingPath={() => {
          setPathDraft(listing?.current_path || '');
          setEditingPath((v) => !v);
        }}
        onPathDraftChange={setPathDraft}
        onSubmitPath={(trimmedPath) => {
          if (activeMedium) {
            void loadDirectory(activeMedium, { path: trimmedPath });
          }
        }}
        onSelectBreadcrumb={(path, folderId) => {
          if (activeMedium) {
            void loadDirectory(activeMedium, { path, folderId });
          }
        }}
        onDragOverBreadcrumb={handleDragOverTarget}
        onDragLeaveBreadcrumb={(bcKey) =>
          setDropHighlight((cur) => (cur?.targetKey === bcKey ? null : cur))
        }
        onDropBreadcrumb={handleDropOnTarget}
        onRefresh={() => void refreshCurrent(false)}
      />

      <div className="flex flex-col items-stretch lg:flex-row lg:flex-wrap lg:items-center lg:justify-between gap-x-3 gap-y-2.5 px-3.5 py-2.5 border-b border-border-subtle bg-surface-subtle/40">
        <ToolbarSearchFilter
          isGdrive={isGdrive}
          searchMode={searchMode}
          searchInput={searchInput}
          searchingGlobal={searchingGlobal}
          kindFilter={kindFilter}
          filteredCount={listing ? entryCounts?.total : undefined}
          loading={loading}
          hasGlobalResults={Boolean(globalResults)}
          onSelectLocalMode={() => {
            setSearchMode('local');
            setGlobalResults(null);
          }}
          onSelectGlobalMode={() => setSearchMode('global')}
          onSearchInputChange={(next) => {
            setSearchInput(next);
            if (!next.trim()) setGlobalResults(null);
          }}
          onSearchClear={() => {
            setSearchInput('');
            setGlobalResults(null);
          }}
          onSubmitGlobalSearch={(e) => void handleGlobalSearch(e)}
          onKindFilterChange={setKindFilter}
        />

        <ToolbarActions
          readOnly={readOnly}
          isGdrive={isGdrive}
          hasListing={Boolean(listing)}
          busyAction={busyAction}
          onOpenMkdir={() => {
            setMkdirName('');
            setShowMkdir(true);
          }}
          onOpenCompareStrm={() => setShowCompareStrm(true)}
          onRefreshRclone={() => void handleNotifyRefresh(true, false)}
          onOpenLocalOrganize={() => setShowLocalOrganize(true)}
          onRefreshEmby={() => void handleNotifyRefresh(false, true)}
        />
      </div>

      <ToolbarStatusBanners
        globalResults={globalResults}
        error={error}
        onExitGlobalSearch={() => {
          setGlobalResults(null);
          setSearchInput('');
          setSearchMode('local');
        }}
      />
    </>
  );
}
