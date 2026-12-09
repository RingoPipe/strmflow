import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Columns2,
  FolderPlus,
  Loader2,
  RefreshCw,
  PanelTop,
} from 'lucide-react';
import type {
  DriveRecord,
  FmStorageMedium,
  SyncTask,
} from '../types';
import { api } from '../api';
import { AddCustomRootModal } from './FileManagerModals';
import { btnPrimaryCls, btnSecondaryCls } from './UiPrimitives';
import { FilePaneView } from './file-manager/FilePaneView';
import type { FmDragPayload, PaneLocation } from './file-manager/fileManagerTypes';

export function FileManagerPanel({
  tasks,
  drives,
  notify,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  onRefreshAll?: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [loadingMedia, setLoadingMedia] = useState(true);
  const [dualPane, setDualPane] = useState(false);
  const [showAddRoot, setShowAddRoot] = useState(false);
  const [activePaneId, setActivePaneId] = useState<'left' | 'right'>('left');

  const [leftLoc, setLeftLoc] = useState<PaneLocation | null>(null);
  const [rightLoc, setRightLoc] = useState<PaneLocation | null>(null);
  const [dragPayload, setDragPayload] = useState<FmDragPayload | null>(null);
  const [reloadSignal, setReloadSignal] = useState(0);

  const loadMedia = useCallback(async () => {
    setLoadingMedia(true);
    try {
      const list = await api.fmListMedia();
      setMedia(list);
    } catch (e: any) {
      notify('error', e.message || '加载存储介质失败');
    } finally {
      setLoadingMedia(false);
    }
  }, [notify]);

  useEffect(() => {
    void loadMedia();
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

  return (
    <div className="space-y-4">
      {/* Top Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-100">文件管理</h2>
          <p className="text-xs text-slate-500 dark:text-zinc-400 mt-0.5">
            统一管理本地目录、挂载目录与 Google Drive，支持右键菜单、Ctrl/Shift 多选、拖放传档、批量重命名与完整同步。
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-md border border-slate-300 dark:border-zinc-700 overflow-hidden bg-white dark:bg-zinc-900">
            <button
              type="button"
              onClick={() => {
                setDualPane(false);
                setActivePaneId('left');
              }}
              className={`inline-flex items-center gap-1.5 h-8 px-3 text-xs font-medium transition-colors ${
                !dualPane
                  ? 'bg-blue-600 text-white'
                  : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
              }`}
            >
              <PanelTop className="h-3.5 w-3.5" />
              单栏浏览
            </button>
            <button
              type="button"
              onClick={() => setDualPane(true)}
              className={`inline-flex items-center gap-1.5 h-8 px-3 text-xs font-medium transition-colors ${
                dualPane
                  ? 'bg-blue-600 text-white'
                  : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
              }`}
            >
              <Columns2 className="h-3.5 w-3.5" />
              双栏分屏
            </button>
          </div>

          <button
            type="button"
            onClick={() => setShowAddRoot(true)}
            className={`${btnSecondaryCls} h-8 text-xs`}
          >
            <FolderPlus className="h-3.5 w-3.5" />
            添加本地目录
          </button>

          <button
            type="button"
            disabled={loadingMedia}
            onClick={() => void loadMedia()}
            className={`${btnSecondaryCls} h-8 text-xs`}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loadingMedia ? 'animate-spin' : ''}`} />
            刷新介质
          </button>
        </div>
      </div>

      {/* Panes */}
      {loadingMedia && media.length === 0 ? (
        <div className="py-20 text-center text-xs text-slate-400">
          <Loader2 className="h-5 w-5 animate-spin mx-auto mb-2 text-blue-500" />
          正在扫描本地与网盘存储介质...
        </div>
      ) : media.length === 0 ? (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-10 text-center text-xs text-slate-400">
          暂未检测到可用存储介质，请先添加本地目录或接入 Google Drive 网盘。
        </div>
      ) : (
        <div className={dualPane ? 'grid grid-cols-1 xl:grid-cols-2 gap-4' : 'grid grid-cols-1 gap-4'}>
          <FilePaneView
            paneId="left"
            paneLabel={dualPane ? '左侧' : undefined}
            isActivePane={activePaneId === 'left'}
            onActivatePane={() => setActivePaneId('left')}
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
            onMediaChanged={loadMedia}
            notify={notify}
          />
          {dualPane && (
            <FilePaneView
              paneId="right"
              paneLabel="右侧"
              isActivePane={activePaneId === 'right'}
              onActivatePane={() => setActivePaneId('right')}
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
              onMediaChanged={loadMedia}
              notify={notify}
            />
          )}
        </div>
      )}

      {showAddRoot && (
        <AddCustomRootModal
          onClose={() => setShowAddRoot(false)}
          onAdded={() => void loadMedia()}
          notify={notify}
        />
      )}
    </div>
  );
}
