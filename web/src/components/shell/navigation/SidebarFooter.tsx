import { memo } from 'react';
import { Database, LogOut, Moon, Sun } from 'lucide-react';
import { useOverviewSelector } from '../../../stores/overviewStore';
import { SseStatusBadge } from '../../SseStatusBadge';

export const SidebarIndexedNodes = memo(function SidebarIndexedNodes() {
  const totalIndexedNodes = useOverviewSelector((ov) => ov?.total_indexed_nodes ?? 0);
  return (
    <div className="flex items-center gap-1.5 text-[11px] leading-normal text-ink-muted tabular-nums">
      <Database className="h-3.5 w-3.5 shrink-0 text-ink-muted" aria-hidden="true" />
      <span className="truncate">已索引 {totalIndexedNodes.toLocaleString()} 节点</span>
    </div>
  );
});

export interface SidebarFooterProps {
  scope: 'desktop' | 'mobile';
  onSelectTab?: () => void;
  dark?: boolean;
  onToggleDark?: () => void;
  authEnabled?: boolean;
  onLogout?: () => void;
}

export const SidebarFooter = memo(function SidebarFooter({
  scope,
  onSelectTab,
  dark,
  onToggleDark,
  authEnabled,
  onLogout,
}: SidebarFooterProps) {
  return (
    <div
      className={`shrink-0 px-4 py-3 border-t border-border-subtle space-y-2 text-xs ${
        scope === 'mobile' ? 'pb-[calc(0.75rem+env(safe-area-inset-bottom,0px))]' : ''
      }`}
    >
      <div className="flex items-center justify-between">
        <SseStatusBadge />
        <span className="font-mono text-[10.5px] text-ink-muted">SQLite</span>
      </div>
      <SidebarIndexedNodes />
      {scope === 'mobile' && (onToggleDark || (authEnabled && onLogout)) && (
        <div className="sm:hidden pt-2 border-t border-border-subtle flex items-center gap-2">
          {onToggleDark && (
            <button
              type="button"
              onClick={onToggleDark}
              className="flex-1 inline-flex items-center justify-center gap-1.5 min-h-[44px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary transition-colors"
            >
              {dark ? (
                <Sun className="h-3.5 w-3.5 text-amber-400" aria-hidden="true" />
              ) : (
                <Moon className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
              )}
              <span>{dark ? '切换浅色' : '切换深色'}</span>
            </button>
          )}
          {authEnabled && onLogout && (
            <button
              type="button"
              onClick={() => {
                onSelectTab?.();
                onLogout();
              }}
              className="flex-1 inline-flex items-center justify-center gap-1.5 min-h-[44px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-danger hover:border-border-danger text-xs leading-none font-medium text-ink-secondary hover:text-ink-danger transition-colors"
            >
              <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
              <span>退出登录</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
});
