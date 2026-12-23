import { memo, useId } from 'react';
import type { ModuleTabKey } from '../types/common';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { LazyModalSlot } from './ui/LazyModalSlot';
import { PageHeader } from './ui/PageHeader';
import { createRetryableLazy } from './shell/retryableLazy';
import { FileManagerHeaderActions } from './file-manager/panel/FileManagerHeaderActions';
import { FileManagerWorkspace } from './file-manager/panel/FileManagerWorkspace';
import { useFileManagerPanelState } from './file-manager/panel/useFileManagerPanelState';

const addCustomRootModalLoader = createRetryableLazy(() =>
  import('./file-manager/modals/AddCustomRootModal').then((m) => ({
    default: m.AddCustomRootModal,
  }))
);

interface FileManagerPanelProps {
  onNavigate?: (tab: ModuleTabKey) => void;
}

export const FileManagerPanel = memo(function FileManagerPanel({
  onNavigate,
}: FileManagerPanelProps) {
  const workspaceHeadingId = useId();
  const state = useFileManagerPanelState();

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full">
      <PageHeader
        title="文件管理"
        description="统一管理本地目录、挂载目录与 Google Drive，支持右键菜单、Ctrl/Shift 多选、拖放传档、批量重命名与完整同步"
        actions={
          <FileManagerHeaderActions
            dualPane={state.dualPane}
            loadingMedia={state.loadingMedia}
            onSelectSinglePane={state.handleSelectSinglePane}
            onSelectDualPane={state.handleSelectDualPane}
            onOpenAddRoot={state.handleOpenAddRoot}
            onRefreshMedia={state.handleRefreshMedia}
            onOpenMediaMigrate={onNavigate ? () => onNavigate('media-migrate') : undefined}
          />
        }
      />

      <FileManagerWorkspace
        workspaceHeadingId={workspaceHeadingId}
        media={state.media}
        loadingMedia={state.loadingMedia}
        dualPane={state.dualPane}
        activePaneId={state.activePaneId}
        defaultLeftId={state.defaultLeftId}
        defaultRightId={state.defaultRightId}
        leftLoc={state.leftLoc}
        rightLoc={state.rightLoc}
        dragPayload={state.dragPayload}
        reloadSignal={state.reloadSignal}
        onActivateLeftPane={state.handleActivateLeftPane}
        onActivateRightPane={state.handleActivateRightPane}
        onDragPayloadChange={state.setDragPayload}
        onLeftLocationChange={state.setLeftLoc}
        onRightLocationChange={state.setRightLoc}
        onAnyPaneShouldReload={state.triggerReloadBoth}
        onMediaChanged={state.handleMediaChanged}
        onOpenAddRoot={state.handleOpenAddRoot}
      />

      <LazyModalPresence open={state.showAddRoot}>
        {(open) => (
          <LazyModalSlot
            loader={addCustomRootModalLoader}
            open={open}
            label="添加本地常用目录"
            contextDescription="当前文件浏览状态已保留"
            onClose={state.handleCloseAddRoot}
            render={(AddCustomRootModal) => (
              <AddCustomRootModal
                open={open}
                onClose={state.handleCloseAddRoot}
                onAdded={state.handleRootAdded}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
});
