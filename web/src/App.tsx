import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import type { AppConfig, ModuleTabKey, SyncTask, TaskFolderMapping } from './types';
import { authApi } from './api/auth';
import {
  reloadForServerBuild,
  subscribeServerBuildChange,
  subscribeUnauthorized,
} from './api/client';
import { createEmptyTask } from './utils/taskHelpers';
import {
  commitHistoryNavigation,
  getCurrentHistoryIdx,
  getInitialTab,
  navigateToTab,
  rollbackHistoryNavigation,
  subscribeToNavigation,
} from './utils/router';
import { clearSseLogs, syncSseConnection } from './stores/sseLogStore';
import { setBrandIcon } from './stores/brandIconStore';
import { usePageSubTitle } from './stores/pageTitleStore';
import { getHasActiveJobs, pollActiveJobs, resetActiveJobsStore } from './stores/activeJobsStore';
import { resetOverviewStore } from './stores/overviewStore';
import { clearAllToasts } from './stores/toastStore';
import { runSessionResetHandlers } from './stores/sessionResetRegistry';
import { type AppDomainKey, domainsForCompletedJobs, useAppDomains } from './hooks/useAppDomains';
import { UnsavedChangesProvider, useUnsavedChanges } from './hooks/useUnsavedChangesGuard';
import { useTheme } from './hooks/useTheme';
import { useVisibilityPolling } from './hooks/useVisibilityPolling';
import { AppNavigation } from './components/shell/AppNavigation';
import { AppHeader } from './components/shell/AppHeader';
import { ActiveJobsBanner, JobStatusAnnouncer } from './components/shell/ActiveJobsBanner';
import { ToastViewport } from './components/shell/ToastViewport';
import { WorkspacePanelRouter } from './components/shell/WorkspacePanelRouter';
import { getActiveNavMeta, MODULE_TAB_LABELS } from './components/shell/navConfig';
import { createRetryableLazy } from './components/shell/retryableLazy';
import { LazyModalPresence, Skeleton } from './components/UiPrimitives';
import { LazyChunkBoundary } from './components/ui/LazyChunkBoundary';
import { LazyModalSlot } from './components/ui/LazyModalSlot';

const loginGateLoader = createRetryableLazy(() =>
  import('./components/shell/LoginGate').then((m) => ({ default: m.LoginGate }))
);
const commandPaletteLoader = createRetryableLazy(() =>
  import('./components/shell/CommandPalette').then((m) => ({ default: m.CommandPalette }))
);
const deleteApprovalsModalLoader = createRetryableLazy(() =>
  import('./components/shell/DeleteApprovalsModal').then((m) => ({
    default: m.DeleteApprovalsModal,
  }))
);

function LoginGateFallback() {
  return (
    <main
      className="sf-app-shell sf-safe-top sf-safe-bottom overflow-y-auto overscroll-y-contain flex items-center justify-center surface-canvas p-4"
      role="status"
      aria-busy="true"
      aria-label="正在加载登录页面"
    >
      <div className="w-full max-w-sm rounded-xl border border-border-default surface-elevated p-6 shadow-modal space-y-4">
        <div className="flex items-center gap-3">
          <Skeleton className="h-9 w-9 rounded-lg" />
          <div className="space-y-1.5 flex-1">
            <Skeleton className="h-4 w-28" />
            <Skeleton className="h-3 w-40" />
          </div>
        </div>
        <Skeleton className="h-9 w-full rounded-lg" />
        <Skeleton className="h-9 w-full rounded-lg" />
        <Skeleton className="h-9 w-full rounded-lg" />
      </div>
    </main>
  );
}

const OVERVIEW_POLL_INTERVAL_MS = 8000;

function getJobPollIntervalMs(): number {
  return getHasActiveJobs() ? 2000 : 4000;
}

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

  const [activeTab, setActiveTab] = useState<ModuleTabKey>(() => getInitialTab());
  const [authRequired, setAuthRequired] = useState(false);
  const authRequiredRef = useRef(authRequired);
  authRequiredRef.current = authRequired;
  const [loggingOut, setLoggingOut] = useState(false);
  const loggingOutRef = useRef(false);
  const [presetTaskDraft, setPresetTaskDraft] = useState<SyncTask | null>(null);
  const [presetDupDriveId, setPresetDupDriveId] = useState<string>('');
  const [showApprovalsModal, setShowApprovalsModal] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [mobileNavOpen, setMobileNavOpen] = useState(false);
  const [pendingServerBuild, setPendingServerBuild] = useState<string | null>(null);

  const hasUnsavedChangesRef = useRef(hasUnsavedChanges);
  hasUnsavedChangesRef.current = hasUnsavedChanges;
  const autoReloadTriggeredRef = useRef(false);

  const mobileMenuBtnRef = useRef<HTMLButtonElement>(null);
  const commandPaletteBtnRef = useRef<HTMLButtonElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const activeTabRef = useRef<ModuleTabKey>(activeTab);
  activeTabRef.current = activeTab;
  const pendingNavigationRef = useRef(false);
  const logoutInFlightRef = useRef(false);
  const pendingHistoryTargetRef = useRef<{ tab: ModuleTabKey; historyIdx: number | null } | null>(
    null
  );

  const navigateTab = useCallback(
    async (nextTab: ModuleTabKey) => {
      if (nextTab === activeTabRef.current || pendingNavigationRef.current) return;
      pendingNavigationRef.current = true;
      try {
        const allowed = await confirmLeave();
        if (!allowed) return;
        setActiveTab(nextTab);
        navigateToTab(nextTab);
      } finally {
        pendingNavigationRef.current = false;
      }
    },
    [confirmLeave]
  );

  useLayoutEffect(() => {
    if (mainRef.current) {
      mainRef.current.scrollTop = 0;
    }
  }, [activeTab]);

  useEffect(() => {
    return subscribeToNavigation((nextTab) => {
      if (pendingNavigationRef.current) {
        const pendingTarget = pendingHistoryTargetRef.current;
        if (pendingTarget) {
          rollbackHistoryNavigation(pendingTarget.tab, {
            targetHistoryIdx: pendingTarget.historyIdx,
            preserveCommittedIdx: true,
          });
        } else {
          rollbackHistoryNavigation(activeTabRef.current);
        }
        return;
      }
      if (nextTab === activeTabRef.current) {
        commitHistoryNavigation();
        return;
      }
      pendingNavigationRef.current = true;
      pendingHistoryTargetRef.current = {
        tab: nextTab,
        historyIdx: getCurrentHistoryIdx(),
      };
      void (async () => {
        try {
          const allowed = await confirmLeave();
          if (!allowed) {
            rollbackHistoryNavigation(activeTabRef.current);
            return;
          }
          commitHistoryNavigation(nextTab);
          setActiveTab(nextTab);
        } finally {
          pendingHistoryTargetRef.current = null;
          pendingNavigationRef.current = false;
        }
      })();
    });
  }, [confirmLeave]);

  const {
    config,
    setConfig,
    accounts,
    pools,
    accountHealth,
    accountDriveRoles,
    drives,
    tasks,
    approvals,
    bootstrapError,
    bootstrapping,
    refreshOverview,
    refreshConfig,
    refreshDomains,
    bootstrapAll,
    resetDomains,
  } = useAppDomains();

  const resetSessionState = useCallback(() => {
    syncSseConnection(false);
    clearSseLogs();
    clearAllToasts();
    resetDomains();
    resetOverviewStore();
    resetActiveJobsStore();
    runSessionResetHandlers();
    setPresetTaskDraft(null);
    setPresetDupDriveId('');
    setShowApprovalsModal(false);
    setCommandPaletteOpen(false);
    setMobileNavOpen(false);
    setPendingServerBuild(null);
  }, [resetDomains]);

  const handleUnauthorized = useCallback(() => {
    if (authRequiredRef.current || loggingOutRef.current) return;
    authRequiredRef.current = true;
    resetSessionState();
    setAuthRequired(true);
  }, [resetSessionState]);

  useEffect(() => {
    return subscribeUnauthorized(handleUnauthorized);
  }, [handleUnauthorized]);

  useEffect(() => {
    return subscribeServerBuildChange((nextBuild) => {
      if (hasUnsavedChangesRef.current) {
        setPendingServerBuild(nextBuild);
        return;
      }
      if (autoReloadTriggeredRef.current) return;
      autoReloadTriggeredRef.current = true;
      reloadForServerBuild();
    });
  }, []);

  const configRef = useRef(config);
  configRef.current = config;
  const pageSubTitle = usePageSubTitle();

  useEffect(() => {
    if (config?.server.brand_icon) {
      setBrandIcon(config.server.brand_icon);
    }
  }, [config?.server.brand_icon]);

  useEffect(() => {
    if (!authRequired) return;
    let active = true;
    const probe = authApi.authStatus?.();
    if (!probe || typeof probe.then !== 'function') {
      return;
    }
    probe
      .then((res) => {
        if (active && res?.brand_icon) {
          setBrandIcon(res.brand_icon);
        }
      })
      .catch(() => {
        // Ignore transient status probe errors on login view.
      });
    return () => {
      active = false;
    };
  }, [authRequired]);

  useEffect(() => {
    if (authRequired) {
      document.title = '登录 · StrmFlow';
      return;
    }
    const label = MODULE_TAB_LABELS[activeTab];
    if (label && pageSubTitle) {
      document.title = `${pageSubTitle} · ${label} · StrmFlow`;
    } else {
      document.title = label ? `${label} · StrmFlow` : 'StrmFlow';
    }
  }, [activeTab, authRequired, pageSubTitle]);

  useEffect(() => {
    const mq = window.matchMedia('(min-width: 1024px)');
    const handleChange = (e: MediaQueryListEvent | MediaQueryList) => {
      if (e.matches) {
        setMobileNavOpen(false);
      }
    };
    handleChange(mq);
    mq.addEventListener('change', handleChange);
    return () => mq.removeEventListener('change', handleChange);
  }, []);

  useEffect(() => {
    if (authRequired) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setCommandPaletteOpen((prev) => !prev);
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [authRequired]);

  useEffect(() => {
    return () => {
      clearAllToasts();
    };
  }, []);

  const loadBootstrap = useCallback(async () => {
    const result = await bootstrapAll();
    if (result.ok) {
      authRequiredRef.current = false;
      setAuthRequired(false);
    }
    return result;
  }, [bootstrapAll]);

  useEffect(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const handleRetryBootstrap = useCallback(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  const refreshDashboard = useCallback(
    () => refreshDomains(['overview', 'drives', 'tasks', 'approvals']),
    [refreshDomains]
  );
  const refreshAccountsDomain = useCallback(
    () => refreshDomains(['accounts', 'overview', 'drives']),
    [refreshDomains]
  );
  const refreshDrivesDomain = useCallback(
    (extra: AppDomainKey[] = []) => refreshDomains(['drives', 'overview', ...extra]),
    [refreshDomains]
  );
  const refreshFilesDomain = useCallback(
    () => refreshDomains(['drives', 'tasks']),
    [refreshDomains]
  );
  const refreshTasksDomain = useCallback(
    () => refreshDomains(['tasks', 'overview', 'approvals']),
    [refreshDomains]
  );
  const refreshApprovalsDomain = useCallback(
    () => refreshDomains(['approvals', 'overview', 'tasks']),
    [refreshDomains]
  );

  const hasConfig = Boolean(config);
  const pollingEnabled = !authRequired && hasConfig && !loggingOut;

  const handleCompletedJobs = useCallback(
    (completedKinds: string[]) => {
      void refreshDomains(domainsForCompletedJobs(completedKinds));
    },
    [refreshDomains]
  );

  const handleJobPoll = useCallback(
    (signal: AbortSignal) =>
      pollActiveJobs({
        signal,
        onCompletedJobs: handleCompletedJobs,
      }),
    [handleCompletedJobs]
  );

  useVisibilityPolling({
    enabled: pollingEnabled,
    intervalMs: OVERVIEW_POLL_INTERVAL_MS,
    immediate: false,
    onPoll: refreshOverview,
  });

  const { trigger: triggerJobPoll } = useVisibilityPolling({
    enabled: pollingEnabled,
    intervalMs: getJobPollIntervalMs,
    immediate: false,
    onPoll: handleJobPoll,
  });

  useEffect(() => {
    if (pollingEnabled) {
      triggerJobPoll();
    }
  }, [activeTab, pollingEnabled, triggerJobPoll]);

  useEffect(() => {
    syncSseConnection(pollingEnabled);
    return () => {
      syncSseConnection(false);
    };
  }, [pollingEnabled]);

  const handleSaveConfig = useCallback(
    async (next: AppConfig, opts?: { restore?: boolean }) => {
      const saved = await authApi.saveConfig(next, opts);
      setConfig(saved);
      await refreshOverview();
    },
    [setConfig, refreshOverview]
  );

  const handleLoginSuccess = useCallback(async () => {
    const result = await loadBootstrap();
    if (result.ok || result.aborted) return;
    if (result.unauthorized) {
      throw new Error('登录会话未生效，请检查浏览器 Cookie 或反向代理配置后重试');
    }
    throw new Error(result.error || '登录成功但初始化数据加载失败，请稍后重试');
  }, [loadBootstrap]);

  const handleLogout = useCallback(() => {
    if (logoutInFlightRef.current) return;
    logoutInFlightRef.current = true;
    void (async () => {
      try {
        const allowed = await confirmLeave();
        if (!allowed) return;
        loggingOutRef.current = true;
        setLoggingOut(true);
        syncSseConnection(false);
        try {
          await authApi.logout();
        } catch {
          // Clear client auth state even if the session was already invalidated
        }
        authRequiredRef.current = true;
        resetSessionState();
        setAuthRequired(true);
      } finally {
        loggingOutRef.current = false;
        setLoggingOut(false);
        logoutInFlightRef.current = false;
      }
    })();
  }, [confirmLeave, resetSessionState]);

  const handleOpenMobileNav = useCallback(() => {
    setMobileNavOpen(true);
  }, []);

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
      setPresetTaskDraft(createEmptyTask(configRef.current, driveId, selectedFolders));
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

  const routerBootstrap = useMemo(
    () => ({
      config,
      error: bootstrapError,
      loading: bootstrapping,
      onRetry: handleRetryBootstrap,
    }),
    [config, bootstrapError, bootstrapping, handleRetryBootstrap]
  );

  const routerDomainData = useMemo(
    () => ({
      accounts,
      pools,
      accountHealth,
      accountDriveRoles,
      drives,
      tasks,
      approvals,
    }),
    [accounts, pools, accountHealth, accountDriveRoles, drives, tasks, approvals]
  );

  const routerPresets = useMemo(
    () => ({
      taskDraft: presetTaskDraft,
      dupDriveId: presetDupDriveId,
    }),
    [presetTaskDraft, presetDupDriveId]
  );

  const routerActions = useMemo(
    () => ({
      onNavigate: navigateTab,
      onSaveConfig: handleSaveConfig,
      onRefreshConfig: refreshConfig,
      onTriggerJobPoll: triggerJobPoll,
      onRefreshDashboard: refreshDashboard,
      onRefreshAccounts: refreshAccountsDomain,
      onRefreshDrives: refreshDrivesDomain,
      onRefreshFiles: refreshFilesDomain,
      onRefreshTasks: refreshTasksDomain,
      onClearPresetDupDriveId: handleClearPresetDupDriveId,
      onCreateTaskFromFolders: handleCreateTaskFromFolders,
      onClearPresetDraft: handleClearPresetDraft,
      onOpenDriveDuplicates: handleOpenDriveDuplicates,
      onOpenApprovalsModal: handleOpenApprovalsModal,
    }),
    [
      navigateTab,
      handleSaveConfig,
      refreshConfig,
      triggerJobPoll,
      refreshDashboard,
      refreshAccountsDomain,
      refreshDrivesDomain,
      refreshFilesDomain,
      refreshTasksDomain,
      handleClearPresetDupDriveId,
      handleCreateTaskFromFolders,
      handleClearPresetDraft,
      handleOpenDriveDuplicates,
      handleOpenApprovalsModal,
    ]
  );

  if (authRequired) {
    return (
      <LazyChunkBoundary
        loader={loginGateLoader}
        label="登录页面"
        description="登录模块加载失败，请重试加载。"
        fallback={<LoginGateFallback />}
        render={(LoginGate) => <LoginGate onLoginSuccess={handleLoginSuccess} />}
      />
    );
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
        accountCount={accounts.length}
        driveCount={drives.length}
        taskCount={tasks.length}
        approvalCount={approvals.length}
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
          approvalCount={approvals.length}
          onOpenApprovalsModal={handleOpenApprovalsModal}
          driveCount={drives.length}
          taskCount={tasks.length}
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

        {pendingServerBuild && (
          <section
            role="status"
            aria-live="polite"
            aria-label="版本更新提示"
            className="shrink-0 border-b border-border-warning bg-surface-warning/90 px-4 sm:px-6 py-2 animate-tab-enter"
          >
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-ink-warning">
              <div className="inline-flex items-center gap-2 min-w-0">
                <RefreshCw className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span className="leading-snug">
                  {hasUnsavedChanges
                    ? '服务端已更新至新版本，当前存在未保存的修改；请先保存或放弃修改后再刷新页面。'
                    : '服务端已更新至新版本，点击立即刷新以加载最新界面。'}
                </span>
              </div>
              <button
                type="button"
                onClick={reloadForServerBuild}
                className="inline-flex items-center justify-center gap-1.5 min-h-[44px] lg:min-h-7 rounded-md border border-border-warning bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-warning hover:bg-surface-warning-hover active:scale-[0.98] transition-colors shrink-0"
              >
                <RefreshCw className="h-3 w-3" aria-hidden="true" />
                立即刷新
              </button>
            </div>
          </section>
        )}

        <ActiveJobsBanner onTriggerJobPoll={triggerJobPoll} />

        <main
          ref={mainRef}
          id="main-content"
          tabIndex={-1}
          className="flex-1 min-w-0 max-w-full overflow-x-hidden overflow-y-auto [scrollbar-gutter:stable] overscroll-y-contain px-3.5 sm:px-6 pt-4 sm:pt-5 sf-safe-main-bottom w-full flex flex-col focus:outline-none scroll-pb-unsaved-bar"
        >
          <div key={activeTab} className="w-full max-w-full min-w-0 flex-1 min-h-0 flex flex-col">
            <WorkspacePanelRouter
              activeTab={activeTab}
              bootstrap={routerBootstrap}
              domainData={routerDomainData}
              presets={routerPresets}
              actions={routerActions}
            />
          </div>
        </main>
      </div>

      <LazyModalPresence open={showApprovalsModal}>
        {(open) => (
          <LazyModalSlot
            loader={deleteApprovalsModalLoader}
            open={open}
            label="待办审批"
            contextDescription="当前工作区状态已保留"
            onClose={handleCloseApprovalsModal}
            render={(DeleteApprovalsModal) => (
              <DeleteApprovalsModal
                open={open}
                approvals={approvals}
                onClose={handleCloseApprovalsModal}
                onRefreshApprovals={refreshApprovalsDomain}
                onTriggerJobPoll={triggerJobPoll}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence open={commandPaletteOpen}>
        {(open) => (
          <LazyModalSlot
            loader={commandPaletteLoader}
            open={open}
            label="全局命令面板"
            contextDescription="当前工作区状态已保留"
            onClose={handleCloseCommandPalette}
            render={(CommandPalette) => (
              <CommandPalette
                open={open}
                onOpenChange={setCommandPaletteOpen}
                activeTab={activeTab}
                theme={theme}
                themeMode={mode}
                approvalCount={approvals.length}
                onNavigate={navigateTab}
                onSelectTheme={setTheme}
                onSelectSystemTheme={handleSelectSystemTheme}
                onOpenApprovalsModal={handleOpenApprovalsModal}
                returnFocusRef={commandPaletteBtnRef}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
