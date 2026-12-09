import { createPortal } from 'react-dom';
import type { SyncTask, SyncTriggerMode } from '../../types';

export interface DryRunMenuState {
  task: SyncTask;
  top: number;
  left: number;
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
  if (!menu) return null;

  return createPortal(
    <>
      <div className="fixed inset-0 z-[75]" onClick={onClose} />
      <div
        style={{ top: menu.top, left: menu.left }}
        className="fixed z-[80] w-44 rounded-xl border border-slate-200/90 dark:border-zinc-700/90 surface-elevated py-1.5 shadow-popover text-xs animate-popover-in"
      >
        {menu.task.drive_id && (
          <>
            <button
              type="button"
              onClick={() => onRunDryRun(menu.task, 'full_tree')}
              className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 transition-colors duration-150"
            >
              演练 · 树同步
            </button>
            <button
              type="button"
              onClick={() => onRunDryRun(menu.task, 'incremental_api')}
              className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 transition-colors duration-150"
            >
              演练 · 增量变更
            </button>
          </>
        )}
        {menu.task.local_mount_root && (
          <button
            type="button"
            onClick={() => onRunDryRun(menu.task, 'full_local')}
            className="w-full text-left px-3 py-1.5 hover:bg-slate-100/90 dark:hover:bg-zinc-800 text-slate-700 dark:text-zinc-200 transition-colors duration-150"
          >
            演练 · 扫本地挂载
          </button>
        )}
      </div>
    </>,
    document.body
  );
}
