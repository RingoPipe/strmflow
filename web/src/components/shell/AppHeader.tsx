import type React from 'react';
import { memo } from 'react';
import { LogOut, Moon, Search, ShieldAlert, Sun } from 'lucide-react';
import type { ThemeId, ThemeMode } from '../../hooks/useTheme';
import { HeaderBreadcrumb } from './app-header/HeaderBreadcrumb';
import { HeaderStatusMetrics } from './app-header/HeaderStatusMetrics';
import { HeaderThemeMenu } from './app-header/HeaderThemeMenu';

export { HeaderStatusMetrics };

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
  theme?: ThemeId;
  themeMode?: ThemeMode;
  systemTheme?: ThemeId;
  onSelectTheme?: (theme: ThemeId) => void;
  onSelectSystemTheme?: () => void;
  onToggleDark: () => void;
  onOpenCommandPalette?: () => void;
  commandPaletteBtnRef?: React.RefObject<HTMLButtonElement>;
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
  theme,
  themeMode,
  systemTheme,
  onSelectTheme,
  onSelectSystemTheme,
  onToggleDark,
  onOpenCommandPalette,
  commandPaletteBtnRef,
  authEnabled,
  onLogout,
}: AppHeaderProps) {
  return (
    <header className="shrink-0 border-b border-border-subtle surface-header sf-safe-top">
      <div className="h-[50px] sf-safe-x sm:px-6 flex items-center justify-between gap-1.5 sm:gap-3 min-w-0">
        <HeaderBreadcrumb
          activeNavGroup={activeNavGroup}
          activeNavLabel={activeNavLabel}
          mobileNavOpen={mobileNavOpen}
          onOpenMobileNav={onOpenMobileNav}
          mobileMenuBtnRef={mobileMenuBtnRef}
        />

        <div className="flex items-center gap-1 sm:gap-2 shrink-0">
          {approvalCount > 0 && (
            <button
              type="button"
              aria-haspopup="dialog"
              onClick={onOpenApprovalsModal}
              className="relative inline-flex items-center justify-center gap-1 sm:gap-1.5 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-full border border-border-warning bg-surface-warning px-2 sm:px-3 text-xs leading-none font-medium text-ink-warning hover:bg-surface-warning-hover active:scale-[0.98] transition-[background-color,transform] duration-150"
            >
              <ShieldAlert className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span className="sr-only sm:not-sr-only">待办审批</span>{' '}
              <span className="rounded-full bg-surface-warning-solid text-white px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums">
                {approvalCount}
              </span>
            </button>
          )}

          <HeaderStatusMetrics driveCount={driveCount} taskCount={taskCount} />

          <span aria-hidden="true" className="hidden md:inline-block h-4 w-px bg-border-subtle" />

          {onOpenCommandPalette && (
            <button
              ref={commandPaletteBtnRef}
              type="button"
              aria-haspopup="dialog"
              onClick={onOpenCommandPalette}
              aria-keyshortcuts="Meta+K Control+K"
              className="inline-flex items-center justify-center sm:justify-between gap-2 sm:gap-4 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2 sm:px-2.5 text-xs leading-none text-ink-muted hover:text-ink-primary active:scale-[0.98] transition-[color,background-color,border-color,transform] duration-150"
            >
              <span className="inline-flex items-center gap-1.5">
                <Search className="h-3.5 w-3.5" aria-hidden="true" />
                <span className="sr-only xl:not-sr-only">跳转或执行命令...</span>
              </span>
              <kbd aria-hidden="true" className="hidden sm:inline-flex sf-kbd">
                ⌘K
              </kbd>
            </button>
          )}

          {onSelectTheme && (
            <HeaderThemeMenu
              dark={dark}
              theme={theme}
              themeMode={themeMode}
              systemTheme={systemTheme}
              onSelectTheme={onSelectTheme}
              onSelectSystemTheme={onSelectSystemTheme}
            />
          )}

          <button
            type="button"
            onClick={onToggleDark}
            title={
              dark ? '切换至浅色主题（将固定为浅色预设）' : '切换至深色主题（将固定为深色预设）'
            }
            className="relative hidden sm:inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
          >
            {dark ? (
              <Sun className="h-3.5 w-3.5 text-amber-400" aria-hidden="true" />
            ) : (
              <Moon className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
            )}
            <span className="hidden sm:inline">{dark ? '切浅色' : '切深色'}</span>
            <span className="sr-only">主题</span>
          </button>

          {authEnabled && (
            <button
              type="button"
              aria-label="退出登录"
              onClick={onLogout}
              className="hidden sm:inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-transparent hover:border-border-default hover:bg-surface-subtle px-2.5 text-xs leading-none font-medium text-ink-muted hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
            >
              <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
              <span className="hidden sm:inline">退出</span>
            </button>
          )}
        </div>
      </div>
    </header>
  );
});
