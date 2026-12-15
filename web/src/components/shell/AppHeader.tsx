import type React from 'react';
import { memo } from 'react';
import { LogOut, Menu, Moon, ShieldAlert, Sun } from 'lucide-react';
import { useOverviewSelector } from '../../stores/overviewStore';
import { usePageSubTitle } from '../../stores/pageTitleStore';
import { BrandLogo } from './BrandLogo';

export const HeaderStatusMetrics = memo(function HeaderStatusMetrics({
  driveCount,
  taskCount,
}: {
  driveCount: number;
  taskCount: number;
}) {
  const enabledTasks = useOverviewSelector((ov) => ov?.enabled_tasks ?? 0);
  const uptimeDisplay = useOverviewSelector((ov) => ov?.uptime_display || '-');
  return (
    <div className="hidden md:flex items-center gap-3 rounded-lg surface-subtle border border-slate-200/80 dark:border-zinc-800 px-3 py-1.5 text-xs leading-none text-ink-muted tabular-nums">
      <span>
        网盘 <b className="font-mono text-slate-800 dark:text-zinc-100">{driveCount}</b>
      </span>
      <span aria-hidden="true" className="text-ink-subtle">
        |
      </span>
      <span>
        任务{' '}
        <b className="font-mono text-slate-800 dark:text-zinc-100">
          {enabledTasks}/{taskCount}
        </b>
      </span>
      <span aria-hidden="true" className="text-ink-subtle">
        |
      </span>
      <span>
        运行 <b className="font-mono text-slate-800 dark:text-zinc-100">{uptimeDisplay}</b>
      </span>
    </div>
  );
});

interface AppHeaderProps {
  activeNavGroup: string;
  activeNavLabel: string;
  mobileNavOpen: boolean;
  onOpenMobileNav: () => void;
  mobileMenuBtnRef: React.RefObject<HTMLButtonElement>;
  approvalCount: number;
  onOpenApprovalsModal: () => void;
  driveCount: number;
  taskCount: number;
  dark: boolean;
  onToggleDark: () => void;
  authEnabled: boolean;
  onLogout: () => void;
}

export const AppHeader = memo(function AppHeader({
  activeNavGroup,
  activeNavLabel,
  mobileNavOpen,
  onOpenMobileNav,
  mobileMenuBtnRef,
  approvalCount,
  onOpenApprovalsModal,
  driveCount,
  taskCount,
  dark,
  onToggleDark,
  authEnabled,
  onLogout,
}: AppHeaderProps) {
  const subTitle = usePageSubTitle();

  return (
    <header className="h-[56px] shrink-0 border-b border-slate-200/85 dark:border-zinc-800/90 surface-header px-3 sm:px-6 flex items-center justify-between gap-2 sm:gap-3">
      <div className="flex items-center gap-2 min-w-0">
        <button
          ref={mobileMenuBtnRef}
          type="button"
          aria-label="打开导航菜单"
          aria-expanded={mobileNavOpen}
          aria-controls="mobile-nav-drawer"
          onClick={onOpenMobileNav}
          className="lg:hidden inline-flex items-center justify-center h-11 w-11 -ml-1 rounded-xl text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800 active:scale-95 transition-all duration-150 shrink-0"
        >
          <Menu className="h-5 w-5" aria-hidden="true" />
        </button>
        <div className="flex items-center gap-2 text-sm leading-snug min-w-0">
          <BrandLogo className="lg:hidden h-7 w-7" />
          <span className="hidden lg:inline text-ink-muted shrink-0">{activeNavGroup}</span>
          <span aria-hidden="true" className="hidden lg:inline text-ink-subtle shrink-0">
            /
          </span>
          <h1 className="text-[15px] lg:text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100 truncate">
            {activeNavLabel}
          </h1>
          {subTitle && (
            <>
              <span aria-hidden="true" className="text-ink-subtle shrink-0">
                /
              </span>
              <span className="text-xs lg:text-sm font-medium text-slate-600 dark:text-zinc-300 truncate">
                {subTitle}
              </span>
            </>
          )}
        </div>
      </div>

      <div className="flex items-center gap-1.5 sm:gap-2.5 shrink-0">
        {approvalCount > 0 && (
          <button
            type="button"
            aria-label={`待确认删除 (${approvalCount})`}
            onClick={onOpenApprovalsModal}
            className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-full border border-border-warning bg-surface-warning px-2.5 sm:px-3 text-xs leading-none font-medium text-ink-warning hover:bg-surface-warning-hover active:scale-[0.98] transition-all duration-150"
          >
            <ShieldAlert className="h-3.5 w-3.5 shrink-0" />
            <span className="hidden sm:inline">待确认删除</span>
            <span className="rounded-full bg-surface-warning-solid text-white px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums">
              {approvalCount}
            </span>
          </button>
        )}

        <HeaderStatusMetrics driveCount={driveCount} taskCount={taskCount} />

        <button
          type="button"
          onClick={onToggleDark}
          aria-label={dark ? '切换浅色主题' : '切换深色主题'}
          className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-xl lg:rounded-lg border border-slate-200/90 dark:border-zinc-700/90 bg-white dark:bg-zinc-800/80 px-3 text-xs leading-none font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-700/80 active:scale-[0.97] transition-all duration-150"
        >
          {dark ? (
            <Sun className="h-3.5 w-3.5 text-amber-400" />
          ) : (
            <Moon className="h-3.5 w-3.5 text-ink-muted" />
          )}
          <span>{dark ? '浅色' : '深色'}</span>
        </button>

        {authEnabled && (
          <button
            type="button"
            aria-label="退出登录"
            onClick={onLogout}
            className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-xl lg:rounded-lg border border-slate-200/90 dark:border-zinc-700/90 bg-white dark:bg-zinc-800/80 px-2.5 sm:px-3 text-xs leading-none font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-700/80 active:scale-[0.97] transition-all duration-150"
          >
            <LogOut className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">退出</span>
          </button>
        )}
      </div>
    </header>
  );
});
