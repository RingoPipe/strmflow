import type React from 'react';
import { memo, useCallback, useId, useMemo } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import type { ModuleTabKey } from '../../types/common';
import { buildNavGroups, type NavGroup } from './navConfig';
import { SidebarFooter, SidebarIndexedNodes } from './navigation/SidebarFooter';
import { SidebarHeader } from './navigation/SidebarHeader';
import { SidebarNavList } from './navigation/SidebarNavList';

export { SidebarIndexedNodes };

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
  return (
    <>
      <SidebarHeader onNavigate={onNavigate} onSelectTab={onSelectTab} />
      <SidebarNavList
        scope={scope}
        navGroupIdBase={navGroupIdBase}
        navGroups={navGroups}
        activeTab={activeTab}
        hasUnsavedChanges={hasUnsavedChanges}
        onNavigate={onNavigate}
        onSelectTab={onSelectTab}
      />
      <SidebarFooter
        scope={scope}
        onSelectTab={onSelectTab}
        dark={dark}
        onToggleDark={onToggleDark}
        authEnabled={authEnabled}
        onLogout={onLogout}
      />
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

  const handleCloseMobileNav = useCallback(
    () => onMobileNavOpenChange(false),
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
              if (mobileMenuBtnRef.current?.isConnected) {
                mobileMenuBtnRef.current.focus();
              }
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
