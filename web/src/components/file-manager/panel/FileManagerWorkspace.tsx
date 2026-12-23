import type { FmStorageMedium } from '../../../types/filemanager';
import { Skeleton } from '../../ui/Status';
import { FilePaneView } from '../FilePaneView';
import type { FmDragPayload, PaneLocation } from '../fileManagerTypes';

export interface FileManagerWorkspaceProps {
  workspaceHeadingId: string;
  media: FmStorageMedium[];
  loadingMedia: boolean;
  dualPane: boolean;
  activePaneId: 'left' | 'right';
  defaultLeftId: string;
  defaultRightId: string;
  leftLoc: PaneLocation | null;
  rightLoc: PaneLocation | null;
  dragPayload: FmDragPayload | null;
  reloadSignal: number;
  onActivateLeftPane: () => void;
  onActivateRightPane: () => void;
  onDragPayloadChange: (payload: FmDragPayload | null) => void;
  onLeftLocationChange: (loc: PaneLocation | null) => void;
  onRightLocationChange: (loc: PaneLocation | null) => void;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
  onOpenAddRoot: () => void;
}

export function FileManagerWorkspace({
  workspaceHeadingId,
  media,
  loadingMedia,
  dualPane,
  activePaneId,
  defaultLeftId,
  defaultRightId,
  leftLoc,
  rightLoc,
  dragPayload,
  reloadSignal,
  onActivateLeftPane,
  onActivateRightPane,
  onDragPayloadChange,
  onLeftLocationChange,
  onRightLocationChange,
  onAnyPaneShouldReload,
  onMediaChanged,
  onOpenAddRoot,
}: FileManagerWorkspaceProps) {
  return (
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
            onActivatePane={onActivateLeftPane}
            media={media}
            initialMediumId={defaultLeftId}
            compact={dualPane}
            peerLocation={dualPane ? rightLoc : null}
            dragPayload={dragPayload}
            onDragPayloadChange={onDragPayloadChange}
            reloadSignal={reloadSignal}
            onLocationChange={onLeftLocationChange}
            onAnyPaneShouldReload={onAnyPaneShouldReload}
            onMediaChanged={onMediaChanged}
            onOpenAddRoot={onOpenAddRoot}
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
              onActivatePane={onActivateRightPane}
              media={media}
              initialMediumId={defaultRightId}
              compact={true}
              peerLocation={leftLoc}
              dragPayload={dragPayload}
              onDragPayloadChange={onDragPayloadChange}
              reloadSignal={reloadSignal}
              onLocationChange={onRightLocationChange}
              onAnyPaneShouldReload={onAnyPaneShouldReload}
              onMediaChanged={onMediaChanged}
              onOpenAddRoot={onOpenAddRoot}
            />
          )}
        </div>
      )}
    </section>
  );
}
