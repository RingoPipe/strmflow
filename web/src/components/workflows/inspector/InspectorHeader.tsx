import { RefreshCw } from 'lucide-react';
import { IconButton } from '../../UiPrimitives';

export interface InspectorHeaderProps {
  rightMode: 'inspector' | 'runs';
  runCount: number;
  onSetRightMode: (mode: 'inspector' | 'runs') => void;
  onRefreshRuns: () => void;
}

export function InspectorHeader({
  rightMode,
  runCount,
  onSetRightMode,
  onRefreshRuns,
}: InspectorHeaderProps) {
  return (
    <div className="px-3 py-2 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between text-xs">
      <div className="flex items-center gap-1">
        <button
          type="button"
          onClick={() => onSetRightMode('inspector')}
          className={`rounded px-2 py-1 font-medium ${
            rightMode === 'inspector'
              ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
              : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
          }`}
        >
          节点配置
        </button>
        <button
          type="button"
          onClick={() => {
            onSetRightMode('runs');
            onRefreshRuns();
          }}
          className={`rounded px-2 py-1 font-medium ${
            rightMode === 'runs'
              ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
              : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
          }`}
        >
          运行记录 ({runCount})
        </button>
      </div>
      {rightMode === 'runs' && (
        <IconButton
          label="刷新运行记录"
          onClick={onRefreshRuns}
          className="p-1 text-ink-muted hover:text-slate-600"
        >
          <RefreshCw className="h-3.5 w-3.5" />
        </IconButton>
      )}
    </div>
  );
}
