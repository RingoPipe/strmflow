import { useEffect, useId, useRef } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import { RefreshCw } from 'lucide-react';

interface InspectorHeaderProps {
  rightMode: 'inspector' | 'runs';
  runCount: number;
  idPrefix?: string;
  onSetRightMode: (mode: 'inspector' | 'runs') => void;
  onRefreshRuns: () => void;
}

export function InspectorHeader({
  rightMode,
  runCount,
  idPrefix,
  onSetRightMode,
  onRefreshRuns,
}: InspectorHeaderProps) {
  const autoPrefix = useId();
  const resolvedPrefix = idPrefix ?? autoPrefix;
  const lastModeRef = useRef<'inspector' | 'runs'>(rightMode);

  useEffect(() => {
    lastModeRef.current = rightMode;
  }, [rightMode]);

  const handleModeChange = (nextMode: string) => {
    const mode = nextMode as 'inspector' | 'runs';
    if (mode === lastModeRef.current) return;
    lastModeRef.current = mode;
    onSetRightMode(mode);
    if (mode === 'runs') {
      onRefreshRuns();
    }
  };

  return (
    <Tabs.Root
      value={rightMode}
      onValueChange={handleModeChange}
      activationMode="automatic"
      className="px-3 py-2 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between text-xs"
    >
      <Tabs.List loop aria-label="工作流检查器视图" className="flex items-center gap-1">
        <Tabs.Trigger
          value="inspector"
          id={`${resolvedPrefix}-tab-inspector`}
          tabIndex={rightMode === 'inspector' ? 0 : -1}
          aria-controls={
            rightMode === 'inspector' ? `${resolvedPrefix}-panel-inspector` : undefined
          }
          className={`rounded px-2 py-1 font-medium focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 ${
            rightMode === 'inspector'
              ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
              : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
          }`}
        >
          节点配置
        </Tabs.Trigger>
        <Tabs.Trigger
          value="runs"
          id={`${resolvedPrefix}-tab-runs`}
          tabIndex={rightMode === 'runs' ? 0 : -1}
          aria-controls={rightMode === 'runs' ? `${resolvedPrefix}-panel-runs` : undefined}
          className={`rounded px-2 py-1 font-medium focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 ${
            rightMode === 'runs'
              ? 'bg-blue-50 text-blue-600 dark:bg-blue-950/60 dark:text-blue-300'
              : 'text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800'
          }`}
        >
          运行记录 ({runCount})
        </Tabs.Trigger>
      </Tabs.List>
      {rightMode === 'runs' && (
        <button
          type="button"
          onClick={onRefreshRuns}
          className="p-1 text-ink-muted hover:text-slate-600 rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40"
          title="刷新运行记录"
          aria-label="刷新运行记录"
        >
          <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      )}
    </Tabs.Root>
  );
}
