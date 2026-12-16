import type React from 'react';
import { memo, useEffect, useRef, useState } from 'react';
import { Check, LogOut, Menu, Moon, Palette, Search, ShieldAlert, Sun } from 'lucide-react';
import { THEME_PRESETS, getThemePreset, type ThemeId } from '../../hooks/useTheme';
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
    <div className="hidden md:flex items-center gap-3 pr-1 text-xs leading-none text-ink-muted tabular-nums">
      <span>
        网盘 <b className="font-medium text-ink-primary">{driveCount}</b>
      </span>
      <span aria-hidden="true" className="h-3 w-px bg-border-default" />
      <span>
        任务{' '}
        <b className="font-medium text-ink-primary">
          {enabledTasks}/{taskCount}
        </b>
      </span>
      <span aria-hidden="true" className="h-3 w-px bg-border-default" />
      <span>
        运行 <b className="font-medium text-ink-primary">{uptimeDisplay}</b>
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
  theme?: ThemeId;
  onSelectTheme?: (theme: ThemeId) => void;
  onToggleDark: () => void;
  onOpenCommandPalette?: () => void;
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
  onSelectTheme,
  onToggleDark,
  onOpenCommandPalette,
  authEnabled,
  onLogout,
}: AppHeaderProps) {
  const subTitle = usePageSubTitle();
  const [themeMenuOpen, setThemeMenuOpen] = useState(false);
  const themeMenuRef = useRef<HTMLDivElement>(null);
  const activeTheme: ThemeId = theme ?? (dark ? 'soft-graphite' : 'fog-light');
  const activePreset = getThemePreset(activeTheme);

  useEffect(() => {
    if (!themeMenuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (themeMenuRef.current && !themeMenuRef.current.contains(event.target as Node)) {
        setThemeMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setThemeMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [themeMenuOpen]);

  return (
    <header className="shrink-0 border-b border-border-subtle surface-header sf-safe-top">
      <div className="h-[50px] sf-safe-x sm:px-6 flex items-center justify-between gap-1.5 sm:gap-3 min-w-0">
        <div className="flex items-center gap-1.5 sm:gap-2 min-w-0 flex-1">
          <button
            ref={mobileMenuBtnRef}
            type="button"
            aria-label="打开导航菜单"
            aria-expanded={mobileNavOpen}
            aria-controls="mobile-nav-drawer"
            onClick={onOpenMobileNav}
            className="lg:hidden inline-flex items-center justify-center h-10 w-10 sm:h-11 sm:w-11 -ml-1 rounded-xl text-ink-secondary hover:bg-black/[0.04] dark:hover:bg-white/[0.06] active:scale-95 transition-all duration-150 shrink-0"
          >
            <Menu className="h-5 w-5" aria-hidden="true" />
          </button>
          <div className="flex items-center gap-1.5 sm:gap-2 text-[13.5px] leading-snug min-w-0 flex-1">
            <BrandLogo className="lg:hidden h-6 w-6 sm:h-7 sm:w-7 shrink-0" />
            <span className="hidden lg:inline text-ink-muted shrink-0">{activeNavGroup}</span>
            <span aria-hidden="true" className="hidden lg:inline text-ink-subtle/60 shrink-0">
              /
            </span>
            <h1 className="text-[14.5px] lg:text-[13.5px] font-semibold tracking-[-0.015em] text-ink-primary truncate min-w-0">
              {activeNavLabel}
            </h1>
            {subTitle && (
              <>
                <span aria-hidden="true" className="hidden sm:inline text-ink-subtle/60 shrink-0">
                  /
                </span>
                <span className="hidden sm:inline text-xs lg:text-[13px] font-medium text-ink-secondary truncate">
                  {subTitle}
                </span>
              </>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1 sm:gap-2 shrink-0">
          {approvalCount > 0 && (
            <button
              type="button"
              aria-label={`待办审批 (${approvalCount})`}
              onClick={onOpenApprovalsModal}
              className="inline-flex items-center justify-center gap-1 sm:gap-1.5 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-full border border-border-warning bg-surface-warning px-2 sm:px-3 text-xs leading-none font-medium text-ink-warning hover:bg-surface-warning-hover active:scale-[0.98] transition-[background-color,transform] duration-150"
            >
              <ShieldAlert className="h-3.5 w-3.5 shrink-0" />
              <span className="hidden sm:inline">待办审批</span>
              <span className="rounded-full bg-surface-warning-solid text-white px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums">
                {approvalCount}
              </span>
            </button>
          )}

          <HeaderStatusMetrics driveCount={driveCount} taskCount={taskCount} />

          <span aria-hidden="true" className="hidden md:inline-block h-4 w-px bg-border-subtle" />

          {onOpenCommandPalette && (
            <button
              type="button"
              onClick={onOpenCommandPalette}
              aria-label="打开命令面板"
              className="inline-flex items-center justify-center sm:justify-between gap-2 sm:gap-4 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2 sm:px-2.5 text-xs leading-none text-ink-muted hover:text-ink-primary active:scale-[0.98] transition-[color,background-color,border-color,transform] duration-150"
            >
              <span className="inline-flex items-center gap-1.5">
                <Search className="h-3.5 w-3.5" aria-hidden="true" />
                <span className="hidden xl:inline">跳转或执行命令...</span>
              </span>
              <kbd className="hidden sm:inline-flex sf-kbd">⌘K</kbd>
            </button>
          )}

          {onSelectTheme && (
            <div ref={themeMenuRef} className="relative">
              <button
                type="button"
                aria-label={`选择主题配色（当前：${activePreset.name}）`}
                aria-haspopup="menu"
                aria-expanded={themeMenuOpen}
                onClick={() => setThemeMenuOpen((prev) => !prev)}
                className="inline-flex items-center justify-center gap-1.5 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2 sm:px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
              >
                <Palette className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
                <span className="hidden sm:inline">{activePreset.name}</span>
              </button>

              {themeMenuOpen && (
                <div
                  role="menu"
                  aria-label="界面主题配色"
                  className="absolute right-0 mt-1.5 w-48 max-w-[calc(100vw-1.5rem)] rounded-xl border border-border-default surface-elevated p-1.5 z-40 animate-popover-in"
                >
                  {THEME_PRESETS.map((preset) => {
                    const selected = preset.id === activeTheme;
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        role="menuitemradio"
                        aria-checked={selected}
                        onClick={() => {
                          onSelectTheme(preset.id);
                          setThemeMenuOpen(false);
                        }}
                        className={`w-full flex items-center justify-between gap-2 rounded-lg px-2.5 min-h-[40px] lg:min-h-0 py-2 text-left text-xs transition-colors duration-100 ${
                          selected
                            ? 'bg-surface-subtle text-ink-primary font-medium'
                            : 'text-ink-secondary hover:bg-surface-subtle/70 hover:text-ink-primary'
                        }`}
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          <span
                            aria-hidden="true"
                            className="h-3.5 w-3.5 rounded-full border border-border-strong shrink-0"
                            style={{ backgroundColor: preset.swatches.bg }}
                          />
                          <span className="truncate">{preset.name}</span>
                        </span>
                        {selected && (
                          <Check
                            className="h-3.5 w-3.5 text-ink-primary shrink-0"
                            aria-hidden="true"
                          />
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          <button
            type="button"
            onClick={onToggleDark}
            aria-label={dark ? '切换浅色主题' : '切换深色主题'}
            className="hidden sm:inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
          >
            {dark ? (
              <Sun className="h-3.5 w-3.5 text-amber-400" />
            ) : (
              <Moon className="h-3.5 w-3.5 text-ink-muted" />
            )}
            <span className="hidden sm:inline">{dark ? '浅色' : '深色'}</span>
          </button>

          {authEnabled && (
            <button
              type="button"
              aria-label="退出登录"
              onClick={onLogout}
              className="hidden sm:inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-transparent hover:border-border-default hover:bg-surface-subtle px-2.5 text-xs leading-none font-medium text-ink-muted hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
            >
              <LogOut className="h-3.5 w-3.5" />
              <span className="hidden sm:inline">退出</span>
            </button>
          )}
        </div>
      </div>
    </header>
  );
});
