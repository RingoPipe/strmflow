import { Clapperboard, Columns2, FolderPlus, PanelTop, RefreshCw } from 'lucide-react';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnSecondaryCls } from '../../ui/styles';

export interface FileManagerHeaderActionsProps {
  dualPane: boolean;
  loadingMedia: boolean;
  onSelectSinglePane: () => void;
  onSelectDualPane: () => void;
  onOpenAddRoot: () => void;
  onRefreshMedia: () => void;
  onOpenMediaMigrate?: () => void;
}

export function FileManagerHeaderActions({
  dualPane,
  loadingMedia,
  onSelectSinglePane,
  onSelectDualPane,
  onOpenAddRoot,
  onRefreshMedia,
  onOpenMediaMigrate,
}: FileManagerHeaderActionsProps) {
  return (
    <>
      <ToggleButtonGroup
        ariaLabel="文件浏览布局"
        className="hidden xl:inline-flex items-center h-8 rounded-lg border border-border-default bg-surface-subtle p-[2px]"
      >
        <ToggleButton
          pressed={!dualPane}
          onClick={onSelectSinglePane}
          className={`inline-flex items-center justify-center gap-1.5 h-full px-2.5 rounded-[6px] text-xs leading-none font-medium transition-[color,background-color,box-shadow] duration-150 ${
            !dualPane
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-secondary hover:text-ink-primary'
          }`}
        >
          <PanelTop className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          单栏浏览
        </ToggleButton>
        <ToggleButton
          pressed={dualPane}
          onClick={onSelectDualPane}
          className={`inline-flex items-center justify-center gap-1.5 h-full px-2.5 rounded-[6px] text-xs leading-none font-medium transition-[color,background-color,box-shadow] duration-150 ${
            dualPane
              ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
              : 'text-ink-secondary hover:text-ink-primary'
          }`}
        >
          <Columns2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          双栏分屏
        </ToggleButton>
      </ToggleButtonGroup>

      {onOpenMediaMigrate && (
        <button
          type="button"
          onClick={onOpenMediaMigrate}
          className={`${btnSecondaryCls} lg:h-8 text-xs`}
        >
          <Clapperboard className="h-3.5 w-3.5" aria-hidden="true" />
          媒体迁移
        </button>
      )}

      <button type="button" onClick={onOpenAddRoot} className={`${btnSecondaryCls} lg:h-8 text-xs`}>
        <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
        添加本地目录
      </button>

      <button
        type="button"
        disabled={loadingMedia}
        onClick={onRefreshMedia}
        className={`${btnSecondaryCls} lg:h-8 text-xs`}
      >
        <RefreshCw
          className={`h-3.5 w-3.5 ${loadingMedia ? 'animate-spin' : ''}`}
          aria-hidden="true"
        />
        刷新介质
      </button>
    </>
  );
}
