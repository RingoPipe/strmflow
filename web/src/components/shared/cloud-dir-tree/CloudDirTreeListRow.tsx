import { ChevronRight, Folder } from 'lucide-react';
import { PathDisplay } from '../../ui/PathDisplay';
import { btnGhostCls } from '../../ui/styles';
import { formatDirectoryActionLabels, type CloudDirTreeNode } from './types';

interface CloudDirTreeListRowProps<TNode extends CloudDirTreeNode> {
  dir: TNode;
  checked: boolean;
  enterLabel: string;
  onToggleSelect?: (item: TNode) => void;
  onEnterDir: (item: TNode) => void;
}

export function CloudDirTreeListRow<TNode extends CloudDirTreeNode>({
  dir,
  checked,
  enterLabel,
  onToggleSelect,
  onEnterDir,
}: CloudDirTreeListRowProps<TNode>) {
  const { selectAriaLabel, enterAriaLabel } = formatDirectoryActionLabels(dir.name, enterLabel);

  return (
    <div
      role="listitem"
      className="flex items-center justify-between gap-2 py-2 px-1 hover:bg-surface-subtle/50"
    >
      <div className="flex items-center gap-2.5 min-w-0 flex-1">
        {onToggleSelect && (
          <input
            type="checkbox"
            checked={checked}
            aria-label={selectAriaLabel}
            onChange={() => onToggleSelect(dir)}
            className="h-3.5 w-3.5 shrink-0 cursor-pointer rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
        )}
        <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <PathDisplay value={dir.name} mono={false} className="text-[13px] text-ink-primary" />
        </div>
      </div>
      <button
        type="button"
        onClick={() => onEnterDir(dir)}
        aria-label={enterAriaLabel}
        className={`${btnGhostCls} shrink-0`}
      >
        {enterLabel} <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>
  );
}
