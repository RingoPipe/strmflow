import type React from 'react';
import { memo, useEffect, useId, useMemo, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { Database, Layers, X } from 'lucide-react';
import { authApi } from '../../api/auth';
import type { ModuleTabKey, UpdateStatusSnapshot } from '../../types';
import { useOverview } from '../../stores/overviewStore';
import { SseStatusBadge } from '../SseStatusBadge';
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

  const versionLabel = `v${status?.current_version ?? '0.2.1'}`;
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
      className="relative inline-flex items-center gap-1.5 rounded-md border border-border-badge bg-surface-badge px-2 py-0.5 font-mono text-[11px] leading-tight text-ink-badge hover:border-blue-400/70 hover:text-blue-600 dark:hover:text-blue-400 transition-colors"
    >
      <span>{versionLabel}</span>
      {hasUpdate && (
        <span
          aria-label="有可用更新"
          className="h-1.5 w-1.5 rounded-full bg-emerald-500 ring-2 ring-emerald-300/60 dark:ring-emerald-500/30"
        />
      )}
    </button>
  );
});

const SidebarIndexedNodes = memo(function SidebarIndexedNodes() {
  const overview = useOverview();
  return (
    <div className="flex items-center gap-1.5 text-[11px] leading-normal text-ink-muted font-mono tabular-nums">
      <Database className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
      <span className="truncate">
        已索引 {(overview?.total_indexed_nodes ?? 0).toLocaleString()} 节点
      </span>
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
}

const SidebarBody = memo(function SidebarBody({
  scope,
  navGroupIdBase,
  navGroups,
  activeTab,
  hasUnsavedChanges = false,
  onNavigate,
  onSelectTab,
}: SidebarBodyProps) {
  return (
    <>
      <div className="h-[56px] shrink-0 px-5 border-b border-slate-200/80 dark:border-zinc-800/90 flex items-center justify-between">
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-gradient-to-b from-blue-500 to-blue-600 text-white shadow-sm shadow-blue-600/25 ring-1 ring-inset ring-white/20">
            <Layers className="h-4 w-4" aria-hidden="true" />
          </div>
          <span className="text-[15px] font-bold leading-none tracking-tight text-slate-900 dark:text-zinc-50">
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
                className="inline-flex items-center justify-center h-11 w-11 lg:h-7 lg:w-7 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 transition-colors duration-150"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </Dialog.Close>
          )}
        </div>
      </div>

      <nav aria-label="主导航" className="flex-1 min-h-0 overflow-y-auto px-3 py-4 space-y-5">
        {navGroups.map((grp, grpIdx) => {
          const groupLabelId = `${navGroupIdBase}-${scope}-group-${grpIdx}`;
          return (
            <div key={grp.group} role="group" aria-labelledby={groupLabelId}>
              <div
                id={groupLabelId}
                className="px-3 mb-1.5 text-[11px] font-semibold tracking-wider text-ink-muted uppercase"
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
                        type="button"
                        aria-current={active ? 'page' : undefined}
                        onClick={() => {
                          onNavigate(item.key);
                          onSelectTab?.();
                        }}
                        className={`group relative w-full flex items-center justify-between rounded-lg px-3 min-h-[44px] lg:min-h-0 py-2.5 lg:py-2 text-[13.5px] leading-snug transition-all duration-150 active:scale-[0.99] ${
                          active
                            ? 'bg-blue-50/95 dark:bg-blue-500/15 text-blue-600 dark:text-blue-400 font-semibold shadow-[inset_0_0_0_1px_rgba(37,99,235,0.12)] dark:shadow-[inset_0_0_0_1px_rgba(59,130,246,0.22)]'
                            : 'text-ink-secondary hover:bg-slate-100/80 dark:hover:bg-zinc-800/70 hover:text-ink-primary font-medium'
                        }`}
                      >
                        {active && (
                          <span
                            aria-hidden="true"
                            className="absolute left-0 top-1/2 -translate-y-1/2 h-4 w-[3px] rounded-r-full bg-blue-600 dark:bg-blue-400"
                          />
                        )}
                        <span className="flex items-center gap-2.5 min-w-0">
                          <Icon
                            aria-hidden="true"
                            className={`h-4 w-4 shrink-0 transition-colors duration-150 ${
                              active
                                ? 'text-blue-600 dark:text-blue-400'
                                : 'text-ink-muted group-hover:text-ink-secondary'
                            }`}
                          />
                          <span className="truncate">{item.label}</span>
                        </span>
                        <span className="flex items-center gap-1.5 shrink-0">
                          {active && hasUnsavedChanges && (
                            <span
                              aria-hidden="true"
                              title="有未保存的修改"
                              data-testid="sidebar-unsaved-dot"
                              className="h-2 w-2 rounded-full bg-amber-500 ring-2 ring-amber-200/70 dark:ring-amber-500/30"
                            />
                          )}
                          {item.badge !== undefined && item.badge > 0 && (
                            <span
                              className={`rounded-full px-2 py-0.5 text-[11px] leading-none font-mono tabular-nums transition-colors duration-150 ${
                                active
                                  ? 'bg-blue-600 text-white shadow-sm shadow-blue-600/20'
                                  : 'bg-surface-badge text-ink-badge border border-border-badge/70 group-hover:bg-slate-200/80 dark:group-hover:bg-zinc-700/80'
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
      </nav>

      <div className="shrink-0 px-4 py-3.5 border-t border-slate-200/80 dark:border-zinc-800/90 surface-subtle space-y-2 text-xs">
        <div className="flex items-center justify-between">
          <SseStatusBadge />
          <span className="rounded border border-border-badge/70 bg-surface-badge px-1.5 py-0.5 font-mono text-[10.5px] text-ink-badge">
            SQLite
          </span>
        </div>
        <SidebarIndexedNodes />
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
      <aside className="hidden lg:flex w-60 shrink-0 h-full border-r border-slate-200/85 dark:border-zinc-800/90 surface-sidebar flex-col">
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
          <Dialog.Overlay className="fixed inset-0 z-50 bg-slate-950/45 dark:bg-black/65 backdrop-blur-[2px] lg:hidden data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out" />
          <Dialog.Content
            id="mobile-nav-drawer"
            aria-modal="true"
            aria-describedby={undefined}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              mobileMenuBtnRef.current?.focus();
            }}
            className="fixed inset-y-0 left-0 z-50 w-[280px] max-w-[82vw] border-r border-slate-200/90 dark:border-zinc-800 surface-sidebar shadow-modal flex flex-col focus:outline-none lg:hidden data-[state=open]:animate-drawer-in data-[state=closed]:animate-drawer-out"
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
            />
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
});
