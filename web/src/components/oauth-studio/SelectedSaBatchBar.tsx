import { Trash2 } from 'lucide-react';

interface SelectedSaBatchBarProps {
  selectedCount: number;
  onOpenCleanup: () => void;
  onClearSelection: () => void;
}

export function SelectedSaBatchBar({
  selectedCount,
  onOpenCleanup,
  onClearSelection,
}: SelectedSaBatchBarProps) {
  if (selectedCount === 0) return null;

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 dark:border-zinc-800 bg-slate-50/80 dark:bg-zinc-900/70 px-4 py-2 text-xs">
      <span className="text-slate-700 dark:text-zinc-200">
        已勾选 <b>{selectedCount}</b> 个 SA，可直接发起联动清理（共享盘 / 群组 / 云端 SA /
        本地记录）
      </span>
      <div className="inline-flex items-center gap-2">
        <button
          type="button"
          onClick={onOpenCleanup}
          className="inline-flex h-7 items-center gap-1 rounded-md bg-red-600 hover:bg-red-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
        >
          <Trash2 className="h-3.5 w-3.5" /> 联动清理流 ({selectedCount})
        </button>
        <button
          type="button"
          onClick={onClearSelection}
          className="h-7 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
        >
          清空选择
        </button>
      </div>
    </div>
  );
}
