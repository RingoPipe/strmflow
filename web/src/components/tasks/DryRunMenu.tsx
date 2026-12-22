import { ChevronDown } from 'lucide-react';
import type { SyncTriggerMode } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { hasLocalMountTarget } from '../../utils/taskHelpers';
import { btnGhostCls } from '../ui/styles';
import { PopoverMenu, PopoverMenuItem } from '../ui/PopoverMenu';

const dryRunItemCls =
  'w-full text-left px-3 py-1.5 cursor-pointer hover:bg-black/[0.05] dark:hover:bg-white/[0.08] focus:bg-black/[0.05] dark:focus:bg-white/[0.08] data-[highlighted]:bg-black/[0.05] dark:data-[highlighted]:bg-white/[0.08] text-ink-primary focus-visible:outline-offset-[-2px] transition-colors duration-150';

export function DryRunMenu({
  task,
  disabled = false,
  onRunDryRun,
}: {
  task: SyncTask;
  disabled?: boolean;
  onRunDryRun: (task: SyncTask, mode: SyncTriggerMode) => void;
}) {
  return (
    <PopoverMenu
      disabled={disabled}
      trigger={
        <button type="button" disabled={disabled} className={btnGhostCls}>
          演练 <ChevronDown className="h-3 w-3" aria-hidden="true" />
        </button>
      }
      align="end"
      sideOffset={4}
      ariaLabel={`${task.name} 演练选项`}
      className="w-44 rounded-xl border border-border-default surface-elevated py-1.5 shadow-popover text-xs"
    >
      {task.drive_id && (
        <>
          <PopoverMenuItem
            onSelect={() => onRunDryRun(task, 'full_tree')}
            className={dryRunItemCls}
          >
            演练 · 树同步
          </PopoverMenuItem>
          <PopoverMenuItem
            onSelect={() => onRunDryRun(task, 'incremental_api')}
            className={dryRunItemCls}
          >
            演练 · 增量变更
          </PopoverMenuItem>
        </>
      )}
      {hasLocalMountTarget(task) && (
        <PopoverMenuItem onSelect={() => onRunDryRun(task, 'full_local')} className={dryRunItemCls}>
          演练 · 扫本地挂载
        </PopoverMenuItem>
      )}
    </PopoverMenu>
  );
}
