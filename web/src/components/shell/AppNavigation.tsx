import type React from 'react';
import {
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Database, LogOut, Moon, Sun, X } from 'lucide-react';
import { authApi } from '../../api/auth';
import type { ModuleTabKey } from '../../types/common';
import type { UpdateStatusSnapshot } from '../../types/config';
import { useOverviewSelector } from '../../stores/overviewStore';
import { SseStatusBadge } from '../SseStatusBadge';
import { BrandLogo } from './BrandLogo';
import { buildNavGroups, type NavGroup } from './navConfig';

const SidebarVersionBadge = memo(function SidebarVersionBadge({
  onOpenUpdateSettings,
}: {
  onOpenUpdateSettings: () => void;
}) {
  const [status, setStatus] = useState<UpdateStatusSnapshot | null>(null);

  useEffect(() => {
    let active = true;
    authApi
      .getUpdateStatus()
      .then((snap) => {
        if (active) setStatus(snap);
      })
      .catch(() => {
        // Ignore transient or unmocked update-status errors in background probe.
      });
    return () => {
      active = false;
    };
  }, []);

  const versionLabel = `v${status?.current_version ?? '0.3.3'}`;
  const hasUpdate = Boolean(status?.latest?.has_update);

  return (
    <button
      type="button"
      onClick={onOpenUpdateSettings}
      title={
        hasUpdate && status?.latest
          ? `发现新版本 ${status.latest.latest_version}，点击前往版本与系统更新`
          : '查看版本与系统更新'
      }
      className="relative inline-flex items-center gap-1.5 rounded-md bg-black/[0.045] dark:bg-white/[0.06] min-h-6 px-2 py-1 font-mono text-[11px] leading-tight text-ink-secondary hover:bg-black/[0.08] dark:hover:bg-white/[0.1] hover:text-ink-primary transition-colors"
    >
      <span>{versionLabel}</span>
      {hasUpdate && (
        <span
          aria-label="有可用更新"
          className="h-1.5 w-1.5 rounded-full bg-indicator-good ring-2 ring-indicator-good/30"
        />
      )}
    </button>
  );
});

export const SidebarIndexedNodes = memo(function SidebarIndexedNodes() {
  const totalIndexedNodes = useOverviewSelector((ov) => ov?.total_indexed_nodes ?? 0);
  return (
    <div className="flex items-center gap-1.5 text-[11px] leading-normal text-ink-muted font-mono tabular-nums">
      <Database className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
      <span className="truncate">已索引 {totalIndexedNodes.toLocaleString()} 节点</span>
    </div>
  );
});

interface SidebarBodyProps {
  scope: 'desktop' | 'mobile';
  navGroupIdBase: string;
  navGroups: NavGroup[];
  activeTab: ModuleTabKey;
  hasUnsavedChanges?: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
  onSelectTab?: () => void;
  dark?: boolean;
  onToggleDark?: () => void;
  authEnabled?: boolean;
  onLogout?: () => void;
}

const SidebarBody = memo(function SidebarBody({
  scope,
  navGroupIdBase,
  navGroups,
  activeTab,
  hasUnsavedChanges = false,
  onNavigate,
  onSelectTab,
  dark,
  onToggleDark,
  authEnabled,
  onLogout,
}: SidebarBodyProps) {
  const navRef = useRef<HTMLElement>(null);
  const itemRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const [pillRect, setPillRect] = useState<{
    top: number;
    height: number;
    width: number;
    left: number;
  } | null>(null);

  const measurePill = useCallback(() => {
    const navEl = navRef.current;
    const btnEl = itemRefs.current[activeTab];
    if (!navEl || !btnEl) {
      setPillRect(null);
      return;
    }
    const navRect = navEl.getBoundingClientRect();
    const btnRect = btnEl.getBoundingClientRect();
    if (btnRect.width === 0 || btnRect.height === 0) {
      setPillRect(null);
      return;
    }
    setPillRect({
      top: btnRect.top - navRect.top + navEl.scrollTop,
      left: btnRect.left - navRect.left + navEl.scrollLeft,
      width: btnRect.width,
      height: btnRect.height,
    });
  }, [activeTab]);

  useLayoutEffect(() => {
    measurePill();
  }, [measurePill, navGroups]);

  useEffect(() => {
    const navEl = navRef.current;
    if (!navEl) return;
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(() => measurePill());
      ro.observe(navEl);
    }
    let alive = true;
    const fonts = typeof document !== 'undefined' ? document.fonts : undefined;
    if (fonts?.ready) {
      void fonts.ready.then(() => {
        if (alive) measurePill();
      });
    }
    return () => {
      alive = false;
      ro?.disconnect();
    };
  }, [measurePill]);

  return (
    <>
      <div className="h-[50px] shrink-0 px-4 border-b border-border-subtle flex items-center justify-between">
        <div className="flex items-center gap-2.5">
          <BrandLogo className="h-7 w-7" />
          <span className="text-[14.5px] font-semibold leading-none tracking-[-0.02em] text-ink-primary">
            StrmFlow
          </span>
        </div>
        <div className="flex items-center gap-2">
          <SidebarVersionBadge
            onOpenUpdateSettings={() => {
              onNavigate('settings');
              window.setTimeout(() => {
                window.dispatchEvent(
                  new CustomEvent('strmflow:open-settings-section', { detail: 'update' })
                );
              }, 0);
              onSelectTab?.();
            }}
          />
          {onSelectTab && (
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="关闭导航菜单"
                className="inline-flex items-center justify-center h-11 w-11 lg:h-7 lg:w-7 rounded-lg text-ink-muted hover:bg-black/[0.05] dark:hover:bg-white/[0.08] hover:text-ink-primary active:scale-95 transition-colors duration-150"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </Dialog.Close>
          )}
        </div>
      </div>

      <nav
        ref={navRef}
        aria-label="主导航"
        className="relative flex-1 min-h-0 overflow-y-auto sf-no-scrollbar px-2.5 py-3.5 flex flex-col gap-5"
      >
        {navGroups.map((grp, grpIdx) => {
          const groupLabelId = `${navGroupIdBase}-${scope}-group-${grpIdx}`;
          return (
            <div key={grp.group} role="group" aria-labelledby={groupLabelId}>
              <div
                id={groupLabelId}
                className="px-2.5 mb-1.5 text-[11px] font-medium tracking-wide text-ink-muted"
              >
                {grp.group}
              </div>
              <ul className="space-y-0.5">
                {grp.items.map((item) => {
                  const Icon = item.icon;
                  const active = activeTab === item.key;
                  return (
                    <li key={item.key}>
                      <button
                        ref={(el) => {
                          itemRefs.current[item.key] = el;
                        }}
                        type="button"
                        aria-current={active ? 'page' : undefined}
                        onClick={() => {
                          onNavigate(item.key);
                          onSelectTab?.();
                        }}
                        className={`group relative z-10 w-full flex items-center justify-between rounded-lg px-2.5 min-h-[44px] lg:min-h-0 py-2.5 lg:py-[7px] text-[13px] leading-snug transition-[color,background-color,transform] duration-150 active:scale-[0.99] ${
                          active
                            ? pillRect
                              ? 'text-ink-primary font-semibold'
                              : 'bg-surface-card dark:bg-surface-elevated border border-border-default text-ink-primary font-semibold'
                            : 'text-ink-secondary hover:bg-black/[0.035] dark:hover:bg-white/[0.045] hover:text-ink-primary font-medium'
                        }`}
                      >
                        <span className="flex items-center gap-2.5 min-w-0">
                          <Icon
                            aria-hidden="true"
                            className={`h-4 w-4 shrink-0 transition-colors duration-150 ${
                              active
                                ? 'text-ink-success'
                                : 'text-ink-muted group-hover:text-ink-secondary'
                            }`}
                          />
                          <span className="truncate">{item.label}</span>
                        </span>
                        <span className="flex items-center gap-1.5 shrink-0">
                          {active && hasUnsavedChanges && (
                            <>
                              <span
                                aria-hidden="true"
                                title="有未保存的修改"
                                data-testid="sidebar-unsaved-dot"
                                className="h-2 w-2 rounded-full bg-indicator-warn ring-2 ring-indicator-warn/30"
                              />
                              <span className="sr-only">（有未保存的修改）</span>
                            </>
                          )}
                          {item.badge !== undefined && item.badge > 0 && (
                            <span
                              className={`rounded-md px-1.5 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                                active
                                  ? 'bg-black/[0.06] dark:bg-white/[0.1] text-ink-primary font-medium'
                                  : 'text-ink-muted group-hover:text-ink-secondary'
                              }`}
                            >
                              {item.badge}
                            </span>
                          )}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          );
        })}
        {pillRect && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute top-0 left-0 rounded-lg bg-surface-card dark:bg-surface-elevated border border-border-default transition-[transform,width,height] duration-200 ease-[var(--ease-spring)]"
            style={{
              width: `${pillRect.width}px`,
              height: `${pillRect.height}px`,
              transform: `translate3d(${pillRect.left}px, ${pillRect.top}px, 0)`,
            }}
          />
        )}
      </nav>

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
                className="flex-1 inline-flex items-center justify-center gap-1.5 min-h-[40px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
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
                className="flex-1 inline-flex items-center justify-center gap-1.5 min-h-[40px] rounded-lg border border-border-default bg-surface-card hover:bg-surface-danger hover:border-border-danger text-xs font-medium text-ink-secondary hover:text-ink-danger transition-colors"
              >
                <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
                <span>退出登录</span>
              </button>
            )}
          </div>
        )}
      </div>
    </>
  );
});

interface AppNavigationProps {
  activeTab: ModuleTabKey;
  hasUnsavedChanges?: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
  mobileNavOpen: boolean;
  onMobileNavOpenChange: (open: boolean) => void;
  mobileMenuBtnRef: React.RefObject<HTMLButtonElement>;
  accountCount: number;
  driveCount: number;
  taskCount: number;
  approvalCount: number;
  dark?: boolean;
  onToggleDark?: () => void;
  authEnabled?: boolean;
  onLogout?: () => void;
}

export const AppNavigation = memo(function AppNavigation({
  activeTab,
  hasUnsavedChanges = false,
  onNavigate,
  mobileNavOpen,
  onMobileNavOpenChange,
  mobileMenuBtnRef,
  accountCount,
  driveCount,
  taskCount,
  approvalCount,
  dark,
  onToggleDark,
  authEnabled,
  onLogout,
}: AppNavigationProps) {
  const navGroupIdBase = useId();
  const navGroups = useMemo(
    () =>
      buildNavGroups({
        accounts: accountCount,
        drives: driveCount,
        tasks: taskCount,
        approvals: approvalCount,
      }),
    [accountCount, driveCount, taskCount, approvalCount]
  );

  const handleCloseMobileNav = useMemo(
    () => () => onMobileNavOpenChange(false),
    [onMobileNavOpenChange]
  );

  return (
    <>
      <aside className="hidden lg:flex w-[232px] shrink-0 h-full border-r border-border-subtle surface-sidebar flex-col">
        <SidebarBody
          scope="desktop"
          navGroupIdBase={navGroupIdBase}
          navGroups={navGroups}
          activeTab={activeTab}
          hasUnsavedChanges={hasUnsavedChanges}
          onNavigate={onNavigate}
        />
      </aside>

      <Dialog.Root open={mobileNavOpen} onOpenChange={onMobileNavOpenChange}>
        <Dialog.Portal>
          <Dialog.Overlay className="fixed inset-0 z-50 bg-surface-scrim/45 dark:bg-surface-scrim/65 backdrop-blur-[2px] lg:hidden data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out" />
          <Dialog.Content
            id="mobile-nav-drawer"
            aria-modal="true"
            aria-describedby={undefined}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              mobileMenuBtnRef.current?.focus();
            }}
            className="fixed inset-y-0 left-0 z-50 w-[280px] max-w-[85vw] sf-safe-top border-r border-border-default surface-sidebar shadow-modal flex flex-col focus:outline-none lg:hidden data-[state=open]:animate-drawer-in data-[state=closed]:animate-drawer-out"
          >
            <Dialog.Title className="sr-only">导航菜单</Dialog.Title>
            <SidebarBody
              scope="mobile"
              navGroupIdBase={navGroupIdBase}
              navGroups={navGroups}
              activeTab={activeTab}
              hasUnsavedChanges={hasUnsavedChanges}
              onNavigate={onNavigate}
              onSelectTab={handleCloseMobileNav}
              dark={dark}
              onToggleDark={onToggleDark}
              authEnabled={authEnabled}
              onLogout={onLogout}
            />
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
});
