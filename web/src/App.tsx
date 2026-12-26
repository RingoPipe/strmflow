import { useCallback, useMemo, useRef, useState } from 'react';
import type { SyncTask, TaskFolderMapping } from './types/tasks';
import { reloadForServerBuild } from './api/client';
import { createEmptyTask } from './utils/taskHelpers';
import { getDrivesSnapshot, useAppConfig, useAppDomainCounts } from './stores/appDomainsStore';
import { UnsavedChangesProvider } from './hooks/UnsavedChangesProvider';
import { useUnsavedChanges } from './hooks/useUnsavedChangesGuard';
import { useTheme } from './hooks/useTheme';
import { AppNavigation } from './components/shell/AppNavigation';
import { AppHeader } from './components/shell/AppHeader';
import { ActiveJobsBanner, JobStatusAnnouncer } from './components/shell/ActiveJobsBanner';
import { ServerUpdateBanner } from './components/shell/ServerUpdateBanner';
import { ToastViewport } from './components/shell/ToastViewport';
import { WorkspacePanelRouter } from './components/shell/WorkspacePanelRouter';
import { getActiveNavMeta } from './components/shell/navConfig';
import { AppShellModals } from './app/AppShellModals';
import { LoginGateView } from './app/LoginGateView';
import { useAppNavigation } from './app/useAppNavigation';
import { useAppSession } from './app/useAppSession';
import { useAppShellEffects } from './app/useAppShellEffects';

export function App() {
  return (
    <UnsavedChangesProvider>
      <AppShell />
    </UnsavedChangesProvider>
  );
}

function AppShell() {
  const { hasUnsavedChanges, confirmLeave } = useUnsavedChanges();
  const {
    dark,
    theme,
    mode,
    systemTheme,
    setTheme,
    setMode,
    toggleDark: handleToggleDark,
  } = useTheme();
  const handleSelectSystemTheme = useCallback(() => setMode('system'), [setMode]);

  const [presetTaskDraft, setPresetTaskDraft] = useState<SyncTask | null>(null);
  const [presetDupDriveId, setPresetDupDriveId] = useState<string>('');
  const [presetAuditTaskId, setPresetAuditTaskId] = useState<string>('');
  const [showApprovalsModal, setShowApprovalsModal] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);

  const mobileMenuBtnRef = useRef<HTMLButtonElement>(null);
  const commandPaletteBtnRef = useRef<HTMLButtonElement>(null);
  const mainRef = useRef<HTMLElement>(null);

  const { activeTab, navigateTab, mobileNavOpen, setMobileNavOpen, handleOpenMobileNav } =
    useAppNavigation({ confirmLeave, mainRef });

  const config = useAppConfig();
  const { accountCount, driveCount, taskCount, approvalCount } = useAppDomainCounts();
  const configRef = useRef(config);
  configRef.current = config;

  const handleResetUiState = useCallback(() => {
    setPresetTaskDraft(null);
    setPresetDupDriveId('');
    setPresetAuditTaskId('');
    setShowApprovalsModal(false);
    setCommandPaletteOpen(false);
    setMobileNavOpen(false);
  }, [setMobileNavOpen]);

  const {
    authRequired,
    pendingServerBuild,
    handleRetryBootstrap,
    handleLoginSuccess,
    handleLogout,
  } = useAppSession({
    activeTab,
    hasConfig: Boolean(config),
    hasUnsavedChanges,
    confirmLeave,
    onResetUiState: handleResetUiState,
  });

  const handleToggleCommandPalette = useCallback(() => {
    setCommandPaletteOpen((prev) => !prev);
  }, []);

  useAppShellEffects({
    authRequired,
    activeTab,
    brandIcon: config?.server.brand_icon,
    onToggleCommandPalette: handleToggleCommandPalette,
  });

  const handleOpenCommandPalette = useCallback(() => {
    setCommandPaletteOpen(true);
  }, []);

  const handleCloseCommandPalette = useCallback(() => {
    setCommandPaletteOpen(false);
  }, []);

  const handleOpenApprovalsModal = useCallback(() => {
    setShowApprovalsModal(true);
  }, []);

  const handleCloseApprovalsModal = useCallback(() => {
    setShowApprovalsModal(false);
  }, []);

  const handleClearPresetDupDriveId = useCallback(() => {
    setPresetDupDriveId('');
  }, []);

  const handleCreateTaskFromFolders = useCallback(
    (driveId: string, selectedFolders: TaskFolderMapping[]) => {
      if (!configRef.current) return;
      const selectedDrive = getDrivesSnapshot().find((drive) => drive.drive_id === driveId);
      setPresetTaskDraft(
        createEmptyTask(configRef.current, driveId, selectedFolders, selectedDrive)
      );
      navigateTab('tasks');
    },
    [navigateTab]
  );

  const handleClearPresetDraft = useCallback(() => {
    setPresetTaskDraft(null);
  }, []);

  const handleOpenDriveDuplicates = useCallback(
    (driveId: string) => {
      setPresetDupDriveId(driveId);
      navigateTab('drives');
    },
    [navigateTab]
  );

  const handleOpenLibraryAudit = useCallback(
    (taskId: string) => {
      setPresetAuditTaskId(taskId);
      navigateTab('emby');
    },
    [navigateTab]
  );

  const handleClearPresetAuditTaskId = useCallback(() => {
    setPresetAuditTaskId('');
  }, []);

  const routerPresets = useMemo(
    () => ({
      taskDraft: presetTaskDraft,
      dupDriveId: presetDupDriveId,
      auditTaskId: presetAuditTaskId,
    }),
    [presetTaskDraft, presetDupDriveId, presetAuditTaskId]
  );

  const routerActions = useMemo(
    () => ({
      onRetryBootstrap: handleRetryBootstrap,
      onNavigate: navigateTab,
      onClearPresetDupDriveId: handleClearPresetDupDriveId,
      onCreateTaskFromFolders: handleCreateTaskFromFolders,
      onClearPresetDraft: handleClearPresetDraft,
      onOpenDriveDuplicates: handleOpenDriveDuplicates,
      onOpenLibraryAudit: handleOpenLibraryAudit,
      onClearPresetAuditTaskId: handleClearPresetAuditTaskId,
      onOpenApprovalsModal: handleOpenApprovalsModal,
    }),
    [
      handleRetryBootstrap,
      navigateTab,
      handleClearPresetDupDriveId,
      handleCreateTaskFromFolders,
      handleClearPresetDraft,
      handleOpenDriveDuplicates,
      handleOpenLibraryAudit,
      handleClearPresetAuditTaskId,
      handleOpenApprovalsModal,
    ]
  );

  if (authRequired) {
    return <LoginGateView onLoginSuccess={handleLoginSuccess} />;
  }

  const activeNav = getActiveNavMeta(activeTab);

  return (
    <div className="sf-app-shell w-full max-w-full overflow-hidden flex surface-canvas text-ink-primary">
      <a
        href="#main-content"
        onClick={(e) => {
          e.preventDefault();
          mainRef.current?.focus();
          mainRef.current?.scrollIntoView?.({ block: 'start' });
        }}
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[80] focus:rounded-lg focus:bg-surface-accent focus:px-3.5 focus:py-2 focus:text-xs focus:font-semibold focus:text-ink-accent focus:shadow-popover"
      >
        跳至主内容
      </a>

      <JobStatusAnnouncer />

      <ToastViewport />

      <AppNavigation
        activeTab={activeTab}
        hasUnsavedChanges={hasUnsavedChanges}
        onNavigate={navigateTab}
        mobileNavOpen={mobileNavOpen}
        onMobileNavOpenChange={setMobileNavOpen}
        mobileMenuBtnRef={mobileMenuBtnRef}
        accountCount={accountCount}
        driveCount={driveCount}
        taskCount={taskCount}
        approvalCount={approvalCount}
        dark={dark}
        onToggleDark={handleToggleDark}
        authEnabled={Boolean(config?.auth.enabled)}
        onLogout={handleLogout}
      />

      <div className="flex-1 flex flex-col min-w-0 max-w-full h-full">
        <AppHeader
          activeNavGroup={activeNav.group}
          activeNavLabel={activeNav.label}
          mobileNavOpen={mobileNavOpen}
          onOpenMobileNav={handleOpenMobileNav}
          mobileMenuBtnRef={mobileMenuBtnRef}
          approvalCount={approvalCount}
          onOpenApprovalsModal={handleOpenApprovalsModal}
          driveCount={driveCount}
          taskCount={taskCount}
          dark={dark}
          theme={theme}
          themeMode={mode}
          systemTheme={systemTheme}
          onSelectTheme={setTheme}
          onSelectSystemTheme={handleSelectSystemTheme}
          onToggleDark={handleToggleDark}
          onOpenCommandPalette={handleOpenCommandPalette}
          commandPaletteBtnRef={commandPaletteBtnRef}
          authEnabled={Boolean(config?.auth.enabled)}
          onLogout={handleLogout}
        />

        <ServerUpdateBanner
          pendingServerBuild={pendingServerBuild}
          hasUnsavedChanges={hasUnsavedChanges}
          onReload={reloadForServerBuild}
        />

        <ActiveJobsBanner />

        <main
          ref={mainRef}
          id="main-content"
          tabIndex={-1}
          className="flex-1 min-w-0 max-w-full overflow-x-hidden overflow-y-auto [scrollbar-gutter:stable] overscroll-y-contain px-3.5 sm:px-6 pt-4 sm:pt-5 sf-safe-main-bottom w-full flex flex-col focus:outline-none scroll-pb-unsaved-bar"
        >
          <div key={activeTab} className="w-full max-w-full min-w-0 flex-1 min-h-0 flex flex-col">
            <WorkspacePanelRouter
              activeTab={activeTab}
              presets={routerPresets}
              actions={routerActions}
            />
          </div>
        </main>
      </div>

      <AppShellModals
        showApprovalsModal={showApprovalsModal}
        onCloseApprovalsModal={handleCloseApprovalsModal}
        commandPaletteOpen={commandPaletteOpen}
        onCommandPaletteOpenChange={setCommandPaletteOpen}
        onCloseCommandPalette={handleCloseCommandPalette}
        activeTab={activeTab}
        theme={theme}
        themeMode={mode}
        approvalCount={approvalCount}
        onNavigate={navigateTab}
        onSelectTheme={setTheme}
        onSelectSystemTheme={handleSelectSystemTheme}
        onOpenApprovalsModal={handleOpenApprovalsModal}
        commandPaletteBtnRef={commandPaletteBtnRef}
      />
    </div>
  );
}
