import { useEffect, useId, useRef } from 'react';
import * as Tabs from '@radix-ui/react-tabs';
import { RefreshCw } from 'lucide-react';
import { IconButton } from '../../ui/IconButton';

interface InspectorHeaderProps {
  rightMode: 'inspector' | 'runs';
  runCount: number;
  loadingRuns?: boolean;
  idPrefix?: string;
  onSetRightMode: (mode: 'inspector' | 'runs') => void;
  onRefreshRuns: () => void;
}

export function InspectorHeader({
  rightMode,
  runCount,
  loadingRuns = false,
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
    if (nextMode !== 'inspector' && nextMode !== 'runs') return;
    if (nextMode === lastModeRef.current) return;
    lastModeRef.current = nextMode;
    onSetRightMode(nextMode);
    if (nextMode === 'runs') {
      onRefreshRuns();
    }
  };

  return (
    <Tabs.Root
      value={rightMode}
      onValueChange={handleModeChange}
      activationMode="automatic"
      className="px-3 py-2 border-b border-border-subtle flex items-center justify-between text-xs"
    >
      <Tabs.List loop aria-label="工作流检查器视图" className="flex items-center gap-1">
        <Tabs.Trigger
          value="inspector"
          id={`${resolvedPrefix}-tab-inspector`}
          tabIndex={rightMode === 'inspector' ? 0 : -1}
          aria-controls={
            rightMode === 'inspector' ? `${resolvedPrefix}-panel-inspector` : undefined
          }
          className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
            rightMode === 'inspector'
              ? 'bg-surface-card text-ink-primary border border-border-default'
              : 'border border-transparent text-ink-muted hover:bg-surface-subtle hover:text-ink-primary'
          }`}
        >
          节点配置
        </Tabs.Trigger>
        <Tabs.Trigger
          value="runs"
          id={`${resolvedPrefix}-tab-runs`}
          tabIndex={rightMode === 'runs' ? 0 : -1}
          aria-controls={rightMode === 'runs' ? `${resolvedPrefix}-panel-runs` : undefined}
          className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
            rightMode === 'runs'
              ? 'bg-surface-card text-ink-primary border border-border-default'
              : 'border border-transparent text-ink-muted hover:bg-surface-subtle hover:text-ink-primary'
          }`}
        >
          <span className="tabular-nums">运行记录 ({runCount})</span>
        </Tabs.Trigger>
      </Tabs.List>
      {rightMode === 'runs' && (
        <IconButton
          label="刷新运行记录"
          aria-busy={loadingRuns || undefined}
          onClick={onRefreshRuns}
          className="p-1 text-ink-muted hover:text-ink-primary"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${loadingRuns ? 'animate-spin' : ''}`}
            aria-hidden="true"
          />
        </IconButton>
      )}
    </Tabs.Root>
  );
}
