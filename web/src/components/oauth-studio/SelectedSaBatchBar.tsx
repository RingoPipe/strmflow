import { Trash2 } from 'lucide-react';
import { FloatingActionDock } from '../ui/PrecisionPrimitives';
import { btnDangerCls, btnGhostCls } from '../ui/styles';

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
  return (
    <FloatingActionDock visible={selectedCount > 0} label="已选 SA 批量操作">
      <span
        className="font-medium text-ink-primary tabular-nums"
        aria-live="polite"
        aria-atomic="true"
      >
        已选 {selectedCount} 个 SA
      </span>
      <span aria-hidden="true" className="hidden sm:inline-block h-3.5 w-px bg-border-default" />
      <button type="button" onClick={onOpenCleanup} className={btnDangerCls}>
        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
        联动清理流 ({selectedCount})
      </button>
      <button type="button" onClick={onClearSelection} className={btnGhostCls}>
        清空选择
      </button>
    </FloatingActionDock>
  );
}
