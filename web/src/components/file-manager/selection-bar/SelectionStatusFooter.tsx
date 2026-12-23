interface SelectionStatusFooterProps {
  entryCounts: {
    total: number;
    folders: number;
    files: number;
  };
  compact: boolean;
  currentPath?: string;
}

export function SelectionStatusFooter({
  entryCounts,
  compact,
  currentPath,
}: SelectionStatusFooterProps) {
  return (
    <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-t border-border-subtle bg-surface-subtle/50 text-[11px] text-ink-muted">
      <span className="truncate tabular-nums">
        共 {entryCounts.total} 项（文件夹 {entryCounts.folders}，文件 {entryCounts.files}）
        {!compact && ' · Ctrl/Shift 多选 · 双击打开 · 右键菜单 · 支持拖拽'}
      </span>
      <span className="font-mono truncate max-w-[45%] shrink-0" title={currentPath || ''}>
        {currentPath || '-'}
      </span>
    </div>
  );
}
