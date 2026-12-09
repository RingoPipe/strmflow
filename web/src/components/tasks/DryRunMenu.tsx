import type { SyncTask, SyncTriggerMode } from '../../types';
import { PopoverMenu } from '../UiPrimitives';

export interface DryRunMenuState {
  task: SyncTask;
  top: number;
  left: number;
  triggerEl?: HTMLButtonElement | null;
}

export function DryRunMenu({
  menu,
  onClose,
  onRunDryRun,
}: {
  menu: DryRunMenuState | null;
  onClose: () => void;
  onRunDryRun: (task: SyncTask, mode: SyncTriggerMode) => void;
}) {
  return (
    <PopoverMenu
      open={Boolean(menu)}
      onClose={onClose}
      top={menu?.top ?? 0}
      left={menu?.left ?? 0}
      triggerEl={menu?.triggerEl}
      ariaLabel={menu ? `${menu.task.name} 演练选项` : '演练选项'}
      className="w-44 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated py-1.5 shadow-popover text-xs animate-popover-in"
    >
      {menu?.task.drive_id && (
        <>
          <button
            type="button"
            role="menuitem"
            onClick={() => onRunDryRun(menu.task, 'full_tree')}
            className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500/50 transition-colors duration-150"
          >
            演练 · 树同步
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => onRunDryRun(menu.task, 'incremental_api')}
            className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500/50 transition-colors duration-150"
          >
            演练 · 增量变更
          </button>
        </>
      )}
      {menu?.task.local_mount_root && (
        <button
          type="button"
          role="menuitem"
          onClick={() => onRunDryRun(menu.task, 'full_local')}
          className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-blue-500/50 transition-colors duration-150"
        >
          演练 · 扫本地挂载
        </button>
      )}
    </PopoverMenu>
  );
}
