import { memo, useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { Columns2, FolderPlus, RefreshCw, PanelTop } from 'lucide-react';
import type { DriveRecord, FmStorageMedium, SyncTask } from '../types';
import { isAbortError } from '../api/client';
import { fileManagerApi } from '../api/filemanager';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { PageHeader } from './ui/PageHeader';
import { Skeleton } from './ui/Status';
import { ToggleButton, ToggleButtonGroup } from './ui/ToggleButtonGroup';
import { btnSecondaryCls } from './ui/styles';
import { FilePaneView } from './file-manager/FilePaneView';
import type { FmDragPayload, PaneLocation } from './file-manager/fileManagerTypes';
import { getErrorMessage } from '../utils/error';
import { createRetryableLazy } from './shell/retryableLazy';
import { LazyModalSlot } from './ui/LazyModalSlot';

const addCustomRootModalLoader = createRetryableLazy(() =>
  import('./file-manager/modals/AddCustomRootModal').then((m) => ({
    default: m.AddCustomRootModal,
  }))
);

export const FileManagerPanel = memo(function FileManagerPanel({
  tasks,
  drives,
  onRefreshConfig,
  notify,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  onRefreshConfig?: () => Promise<void>;
  onRefreshAll?: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const workspaceHeadingId = useId();
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [loadingMedia, setLoadingMedia] = useState(true);
  const [dualPane, setDualPane] = useState(false);
  const [showAddRoot, setShowAddRoot] = useState(false);
  const [activePaneId, setActivePaneId] = useState<'left' | 'right'>('left');

  const [leftLoc, setLeftLoc] = useState<PaneLocation | null>(null);
  const [rightLoc, setRightLoc] = useState<PaneLocation | null>(null);
  const [dragPayload, setDragPayload] = useState<FmDragPayload | null>(null);
  const [reloadSignal, setReloadSignal] = useState(0);
  const mediaAbortRef = useRef<AbortController | null>(null);

  const loadMedia = useCallback(async () => {
    mediaAbortRef.current?.abort();
    const ctrl = new AbortController();
    mediaAbortRef.current = ctrl;
    setLoadingMedia(true);
    try {
      const list = await fileManagerApi.fmListMedia({ signal: ctrl.signal });
      if (mediaAbortRef.current !== ctrl) return;
      setMedia(list);
    } catch (e: unknown) {
      if (isAbortError(e)) return;
      notify('error', getErrorMessage(e, '加载存储介质失败'));
    } finally {
      if (mediaAbortRef.current === ctrl) {
        setLoadingMedia(false);
      }
    }
  }, [notify]);

  useEffect(() => {
    void loadMedia();
    return () => {
      mediaAbortRef.current?.abort();
    };
  }, [loadMedia, drives.length, tasks.length]);

  const defaultLeftId = useMemo(() => {
    const gd = media.find((m) => m.medium === 'gdrive');
    return gd?.id || media[0]?.id || '';
  }, [media]);

  const defaultRightId = useMemo(() => {
    const local = media.find((m) => m.medium === 'local');
    return local?.id || media[1]?.id || media[0]?.id || '';
  }, [media]);

  const triggerReloadBoth = useCallback(() => {
    setReloadSignal((n) => n + 1);
  }, []);

  const handleActivateLeftPane = useCallback(() => {
    setActivePaneId('left');
  }, []);

  const handleActivateRightPane = useCallback(() => {
    setActivePaneId('right');
  }, []);

  const handleOpenAddRoot = useCallback(() => {
    setShowAddRoot(true);
  }, []);

  const handleCloseAddRoot = useCallback(() => {
    setShowAddRoot(false);
  }, []);

  const handleMediaChanged = useCallback(async () => {
    await Promise.all([loadMedia(), onRefreshConfig?.()]);
  }, [loadMedia, onRefreshConfig]);

  const handleRootAdded = useCallback(() => {
    void handleMediaChanged();
  }, [handleMediaChanged]);

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full">
      <PageHeader
        title="文件管理"
        description="统一管理本地目录、挂载目录与 Google Drive，支持右键菜单、Ctrl/Shift 多选、拖放传档、批量重命名与完整同步"
        actions={
          <>
            <ToggleButtonGroup
              ariaLabel="文件浏览布局"
              className="hidden xl:inline-flex rounded-lg border border-border-default bg-surface-subtle p-0.5"
            >
              <ToggleButton
                pressed={!dualPane}
                onClick={() => {
                  setDualPane(false);
                  setActivePaneId('left');
                }}
                className={`inline-flex items-center gap-1.5 h-11 lg:h-7 px-3 rounded-[6px] text-xs font-medium transition-[color,background-color,box-shadow] duration-150 ${
                  !dualPane
                    ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <PanelTop className="h-3.5 w-3.5" aria-hidden="true" />
                单栏浏览
              </ToggleButton>
              <ToggleButton
                pressed={dualPane}
                onClick={() => setDualPane(true)}
                className={`inline-flex items-center gap-1.5 h-11 lg:h-7 px-3 rounded-[6px] text-xs font-medium transition-[color,background-color,box-shadow] duration-150 ${
                  dualPane
                    ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                    : 'text-ink-secondary hover:text-ink-primary'
                }`}
              >
                <Columns2 className="h-3.5 w-3.5" aria-hidden="true" />
                双栏分屏
              </ToggleButton>
            </ToggleButtonGroup>

            <button
              type="button"
              onClick={handleOpenAddRoot}
              className={`${btnSecondaryCls} lg:h-8 text-xs`}
            >
              <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
              添加本地目录
            </button>

            <button
              type="button"
              disabled={loadingMedia}
              onClick={() => void loadMedia()}
              className={`${btnSecondaryCls} lg:h-8 text-xs`}
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loadingMedia ? 'animate-spin' : ''}`}
                aria-hidden="true"
              />
              刷新介质
            </button>
          </>
        }
      />

      <section aria-labelledby={workspaceHeadingId} className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <h2
              id={workspaceHeadingId}
              className="text-[13.5px] font-semibold leading-snug tracking-tight text-ink-primary"
            >
              文件浏览工作区
            </h2>
            <span className="inline-flex items-center rounded-full bg-surface-subtle border border-border-subtle px-2 py-0.5 font-mono text-[11px] leading-none text-ink-secondary tabular-nums">
              {dualPane ? '双栏' : '单栏'}
            </span>
          </div>
        </div>
        {loadingMedia && media.length === 0 ? (
          <div className="rounded-[14px] border border-border-default surface-card p-5 space-y-3">
            <div className="flex items-center gap-2.5">
              <Skeleton className="h-8 w-64 rounded-lg" />
              <Skeleton className="h-8 w-24 rounded-lg ml-auto" />
            </div>
            <div className="space-y-2.5 pt-2">
              {[0, 1, 2, 3, 4].map((idx) => (
                <Skeleton key={idx} className="h-9 w-full rounded-lg" />
              ))}
            </div>
          </div>
        ) : media.length === 0 ? (
          <div className="rounded-[14px] border border-border-default surface-card p-10 text-center text-xs text-ink-muted">
            暂未检测到可用存储介质，请先添加本地目录或接入 Google Drive 网盘。
          </div>
        ) : (
          <div
            className={
              dualPane
                ? 'grid grid-cols-1 xl:grid-cols-[minmax(0,1fr)_12px_minmax(0,1fr)] gap-y-4 xl:gap-x-2 items-stretch'
                : 'grid grid-cols-1 gap-4'
            }
          >
            <FilePaneView
              paneId="left"
              paneLabel={dualPane ? '左侧' : undefined}
              isActivePane={activePaneId === 'left'}
              onActivatePane={handleActivateLeftPane}
              media={media}
              tasks={tasks}
              initialMediumId={defaultLeftId}
              compact={dualPane}
              peerLocation={dualPane ? rightLoc : null}
              dragPayload={dragPayload}
              onDragPayloadChange={setDragPayload}
              reloadSignal={reloadSignal}
              onLocationChange={setLeftLoc}
              onAnyPaneShouldReload={triggerReloadBoth}
              onMediaChanged={handleMediaChanged}
              onOpenAddRoot={handleOpenAddRoot}
              notify={notify}
            />
            {dualPane && (
              <div
                aria-hidden="true"
                className="hidden xl:flex items-center justify-center rounded-lg border border-border-subtle bg-surface-subtle/50"
              >
                <svg
                  className="w-[5px] h-[18px] text-ink-subtle/70"
                  viewBox="0 0 5 18"
                  fill="currentColor"
                >
                  <circle cx="1.2" cy="3" r="1" />
                  <circle cx="3.8" cy="3" r="1" />
                  <circle cx="1.2" cy="9" r="1" />
                  <circle cx="3.8" cy="9" r="1" />
                  <circle cx="1.2" cy="15" r="1" />
                  <circle cx="3.8" cy="15" r="1" />
                </svg>
              </div>
            )}
            {dualPane && (
              <FilePaneView
                paneId="right"
                paneLabel="右侧"
                isActivePane={activePaneId === 'right'}
                onActivatePane={handleActivateRightPane}
                media={media}
                tasks={tasks}
                initialMediumId={defaultRightId}
                compact={true}
                peerLocation={leftLoc}
                dragPayload={dragPayload}
                onDragPayloadChange={setDragPayload}
                reloadSignal={reloadSignal}
                onLocationChange={setRightLoc}
                onAnyPaneShouldReload={triggerReloadBoth}
                onMediaChanged={handleMediaChanged}
                onOpenAddRoot={handleOpenAddRoot}
                notify={notify}
              />
            )}
          </div>
        )}
      </section>

      <LazyModalPresence open={showAddRoot}>
        {(open) => (
          <LazyModalSlot
            loader={addCustomRootModalLoader}
            open={open}
            label="添加本地常用目录"
            contextDescription="当前文件浏览状态已保留"
            onClose={handleCloseAddRoot}
            render={(AddCustomRootModal) => (
              <AddCustomRootModal
                open={open}
                onClose={handleCloseAddRoot}
                onAdded={handleRootAdded}
                notify={notify}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
});
