import React, { Suspense, lazy, useCallback, useEffect, useId, useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import {
  AlertCircle,
  Bell,
  CheckCircle2,
  Database,
  FolderOpen,
  FolderSync,
  HardDrive,
  History,
  Info,
  KeyRound,
  Layers,
  LayoutDashboard,
  Loader2,
  Lock,
  LogOut,
  Menu,
  Moon,
  Pause,
  Play,
  RefreshCw,
  Server,
  Settings,
  ShieldAlert,
  Square,
  Sun,
  Terminal,
  Tv,
  Workflow,
  X,
} from 'lucide-react';
import type { ActiveJob, AppConfig, ModuleTabKey, SyncTask } from './types';
import { api, isAbortError } from './api';
import { getErrorMessage } from './utils/error';
import { createEmptyTask } from './utils/taskHelpers';
import { getInitialTab, navigateToTab, subscribeToNavigation } from './utils/router';
import { syncSseConnection } from './stores/sseLogStore';
import {
  type AppDomainKey,
  domainsForCompletedJobs,
  useAppDomains,
} from './hooks/useAppDomains';
import { SseStatusBadge } from './components/SseStatusBadge';
import {
  Modal,
  Skeleton,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  useConfirm,
} from './components/UiPrimitives';

const DashboardPanel = lazy(() =>
  import('./components/DashboardPanel').then((m) => ({ default: m.DashboardPanel }))
);
const OAuthStudioPanel = lazy(() =>
  import('./components/OAuthStudioPanel').then((m) => ({ default: m.OAuthStudioPanel }))
);
const DrivesPanel = lazy(() =>
  import('./components/DrivesPanel').then((m) => ({ default: m.DrivesPanel }))
);
const FileManagerPanel = lazy(() =>
  import('./components/FileManagerPanel').then((m) => ({ default: m.FileManagerPanel }))
);
const TasksPanel = lazy(() =>
  import('./components/TasksPanel').then((m) => ({ default: m.TasksPanel }))
);
const WorkflowsPanel = lazy(() =>
  import('./components/WorkflowsPanel').then((m) => ({ default: m.WorkflowsPanel }))
);
const StoragePanel = lazy(() =>
  import('./components/StoragePanel').then((m) => ({ default: m.StoragePanel }))
);
const EmbyPluginPanel = lazy(() =>
  import('./components/EmbyPluginPanel').then((m) => ({ default: m.EmbyPluginPanel }))
);
const NotifyPipelinesPanel = lazy(() =>
  import('./components/NotifyPipelinesPanel').then((m) => ({ default: m.NotifyPipelinesPanel }))
);
const LogsCenterPanel = lazy(() =>
  import('./components/LogsCenterPanel').then((m) => ({ default: m.LogsCenterPanel }))
);
const SystemSettingsPanel = lazy(() =>
  import('./components/SystemSettingsPanel').then((m) => ({ default: m.SystemSettingsPanel }))
);

interface ToastMsg {
  id: number;
  type: 'success' | 'error' | 'info';
  text: string;
  closing?: boolean;
}

const MODULE_TAB_LABELS: Record<ModuleTabKey, string> = {
  dashboard: '仪表盘',
  accounts: '账号授权',
  drives: '网盘与目录树',
  files: '文件管理',
  tasks: '同步任务',
  workflows: '工作流编排',
  records: '执行记录',
  storage: '挂载与缓存',
  emby: '媒体服务器',
  notify: '消息与 Webhook',
  settings: '系统设置',
  logs: '运行日志',
};

interface TrackedJobSnapshot {
  kind: string;
  targetName: string;
  actionLabel: string;
  state: ActiveJob['state'];
}

function ViewSkeleton() {
  return (
    <div className="space-y-5 animate-view-enter" aria-label="加载中">
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        {[0, 1, 2, 3].map((idx) => (
          <div
            key={idx}
            className="rounded-xl border border-slate-200/80 dark:border-zinc-800/90 surface-card p-5 space-y-3"
          >
            <div className="flex items-center justify-between">
              <Skeleton className="h-3.5 w-24" />
              <Skeleton className="h-8 w-8 rounded-lg" />
            </div>
            <Skeleton className="h-7 w-28" />
            <Skeleton className="h-3 w-36" />
          </div>
        ))}
      </div>
      <div className="rounded-xl border border-slate-200/80 dark:border-zinc-800/90 surface-card p-5 space-y-3.5">
        <Skeleton className="h-4 w-44" />
        <div className="space-y-2.5 pt-1">
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-4/5 rounded-lg" />
        </div>
      </div>
    </div>
  );
}

function JobElapsedSec({ job, fetchedAt }: { job: ActiveJob; fetchedAt: number }) {
  const [tick, setTick] = useState(() => Date.now());
  const isPaused = job.state === 'paused';
  useEffect(() => {
    if (isPaused) return;
    const t = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(t);
  }, [isPaused]);
  const deltaSincePoll = isPaused ? 0 : Math.max(0, Math.floor((tick - fetchedAt) / 1000));
  const elapsedSec =
    typeof job.elapsed_seconds === 'number'
      ? job.elapsed_seconds + deltaSincePoll
      : Math.max(0, Math.floor((tick - new Date(job.started_at).getTime()) / 1000));
  return (
    <span className="font-mono text-[11px] text-blue-600/80 dark:text-blue-400/80">
      {elapsedSec}s
    </span>
  );
}

export function App() {
  const [dark, setDark] = useState<boolean>(() => {
    const saved = localStorage.getItem('strmflow_theme');
    return saved ? saved === 'dark' : false;
  });

  const [activeTab, setActiveTab] = useState<ModuleTabKey>(() => getInitialTab());
  const [isVisible, setIsVisible] = useState<boolean>(
    () => typeof document === 'undefined' || document.visibilityState !== 'hidden'
  );
  const [authRequired, setAuthRequired] = useState(false);
  const [loginUser, setLoginUser] = useState('admin');
  const [loginPass, setLoginPass] = useState('');
  const [loginErr, setLoginErr] = useState('');
  const loginUserId = useId();
  const loginPassId = useId();
  const navGroupIdBase = useId();
  const mobileMenuBtnRef = useRef<HTMLButtonElement>(null);
  const mainRef = useRef<HTMLElement>(null);
  const activeTabRef = useRef<ModuleTabKey>(activeTab);
  activeTabRef.current = activeTab;
  const navGuardRef = useRef<(() => Promise<boolean> | boolean) | null>(null);

  const registerNavGuard = useCallback((guard: (() => Promise<boolean> | boolean) | null) => {
    navGuardRef.current = guard;
  }, []);

  const navigateTab = useCallback(async (nextTab: ModuleTabKey) => {
    if (nextTab === activeTabRef.current) return;
    if (navGuardRef.current) {
      const allowed = await navGuardRef.current();
      if (!allowed) return;
    }
    setActiveTab(nextTab);
    navigateToTab(nextTab);
  }, []);

  useEffect(() => {
    return subscribeToNavigation((nextTab) => {
      setActiveTab(nextTab);
    });
  }, []);

  const handleUnauthorized = useCallback(() => {
    setAuthRequired(true);
  }, []);

  const {
    overview,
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
    refreshDomains,
    bootstrapAll,
  } = useAppDomains(handleUnauthorized);

  const [activeJobs, setActiveJobs] = useState<ActiveJob[]>([]);
  const [jobsFetchedAt, setJobsFetchedAt] = useState<number>(() => Date.now());
  const [jobAnnouncement, setJobAnnouncement] = useState<string>('');
  const jobReqSeqRef = useRef(0);
  const jobPollAbortRef = useRef<AbortController | null>(null);
  const overviewPollAbortRef = useRef<AbortController | null>(null);
  const prevVisibleRef = useRef<boolean>(isVisible);
  const prevActiveJobsRef = useRef<Map<string, TrackedJobSnapshot>>(new Map());
  const prevJobsSigRef = useRef<string>('');

  const [presetTaskDraft, setPresetTaskDraft] = useState<SyncTask | null>(null);
  const [presetDupDriveId, setPresetDupDriveId] = useState<string>('');
  const [toasts, setToasts] = useState<ToastMsg[]>([]);
  const [showApprovalsModal, setShowApprovalsModal] = useState(false);
  const [approvalBusyId, setApprovalBusyId] = useState('');
  const [mobileNavOpen, setMobileNavOpen] = useState(false);
  const confirmDialog = useConfirm();

  useEffect(() => {
    const root = document.documentElement;
    if (dark) {
      root.classList.add('dark');
      localStorage.setItem('strmflow_theme', 'dark');
    } else {
      root.classList.remove('dark');
      localStorage.setItem('strmflow_theme', 'light');
    }
  }, [dark]);

  useEffect(() => {
    if (authRequired) {
      document.title = '登录 · StrmFlow';
      return;
    }
    const label = MODULE_TAB_LABELS[activeTab];
    document.title = label ? `${label} · StrmFlow` : 'StrmFlow';
  }, [activeTab, authRequired]);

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

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.map((t) => (t.id === id ? { ...t, closing: true } : t)));
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 200);
  }, []);

  const notify = useCallback(
    (type: 'success' | 'error' | 'info', text: string) => {
      const id = Date.now() + Math.random();
      setToasts((prev) => [...prev.slice(-3), { id, type, text, closing: false }]);
      setTimeout(() => {
        dismissToast(id);
      }, 3400);
    },
    [dismissToast]
  );

  const loadBootstrap = useCallback(async () => {
    const ok = await bootstrapAll();
    if (ok) {
      setAuthRequired(false);
    }
  }, [bootstrapAll]);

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
    () => refreshDomains(['approvals', 'overview']),
    [refreshDomains]
  );

  const triggerOverviewPoll = useCallback(() => {
    overviewPollAbortRef.current?.abort();
    const ctrl = new AbortController();
    overviewPollAbortRef.current = ctrl;
    void refreshOverview(ctrl.signal);
  }, [refreshOverview]);

  const triggerJobPoll = useCallback(() => {
    if (authRequired) return;
    if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
    jobPollAbortRef.current?.abort();
    const ctrl = new AbortController();
    jobPollAbortRef.current = ctrl;
    const seq = ++jobReqSeqRef.current;
    api
      .listActiveJobs({ signal: ctrl.signal })
      .then((jobs) => {
        if (seq < jobReqSeqRef.current) return;
        const prevMap = prevActiveJobsRef.current;
        const nextJobsMap = new Map<string, TrackedJobSnapshot>(
          jobs.map((j) => [
            j.id,
            {
              kind: j.kind,
              targetName: j.target_name,
              actionLabel: j.action_label,
              state: j.state,
            },
          ])
        );
        const transitionMessages: string[] = [];
        for (const j of jobs) {
          const prev = prevMap.get(j.id);
          if (!prev) {
            if (j.state === 'paused') {
              transitionMessages.push(`后台任务「${j.target_name}」${j.action_label}已暂停`);
            } else if (j.state === 'cancelling') {
              transitionMessages.push(`后台任务「${j.target_name}」正在停止`);
            } else {
              transitionMessages.push(`后台任务「${j.target_name}」${j.action_label}已开始`);
            }
          } else if (prev.state !== j.state) {
            if (j.state === 'paused') {
              transitionMessages.push(`后台任务「${j.target_name}」已暂停`);
            } else if (j.state === 'cancelling') {
              transitionMessages.push(`后台任务「${j.target_name}」正在停止`);
            } else if (prev.state === 'paused' && j.state === 'running') {
              transitionMessages.push(`后台任务「${j.target_name}」已继续`);
            }
          }
        }
        const completedKinds: string[] = [];
        for (const [oldId, oldJob] of prevMap.entries()) {
          if (!nextJobsMap.has(oldId)) {
            completedKinds.push(oldJob.kind);
            transitionMessages.push(
              `后台任务「${oldJob.targetName}」${oldJob.actionLabel}已完成`
            );
          }
        }
        prevActiveJobsRef.current = nextJobsMap;
        if (transitionMessages.length > 0) {
          setJobAnnouncement(transitionMessages.join('；'));
        }
        const sig = jobs
          .map((j) => `${j.id}|${j.state}|${j.phase}|${j.processed}|${j.total ?? ''}`)
          .join(';');
        if (sig !== prevJobsSigRef.current) {
          prevJobsSigRef.current = sig;
          setActiveJobs(jobs);
          setJobsFetchedAt(Date.now());
        }
        if (completedKinds.length > 0) {
          void refreshDomains(domainsForCompletedJobs(completedKinds));
        }
      })
      .catch((err: unknown) => {
        if (isAbortError(err)) return;
        if ((err as { message?: string })?.message === 'UNAUTHORIZED') {
          handleUnauthorized();
        }
      });
  }, [authRequired, handleUnauthorized, refreshDomains]);

  useEffect(() => {
    const onVisibilityChange = () => {
      setIsVisible(document.visibilityState !== 'hidden');
    };
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, []);

  useEffect(() => {
    void loadBootstrap();
    return () => {
      jobPollAbortRef.current?.abort();
      overviewPollAbortRef.current?.abort();
    };
  }, [loadBootstrap]);

  const hasConfig = Boolean(config);
  const hasActiveJobs = activeJobs.length > 0;

  useEffect(() => {
    const wasVisible = prevVisibleRef.current;
    prevVisibleRef.current = isVisible;
    if (!wasVisible && isVisible && !authRequired && hasConfig) {
      triggerOverviewPoll();
      triggerJobPoll();
    }
  }, [isVisible, authRequired, hasConfig, triggerOverviewPoll, triggerJobPoll]);

  useEffect(() => {
    if (authRequired || !isVisible || !hasConfig) {
      jobPollAbortRef.current?.abort();
      overviewPollAbortRef.current?.abort();
      return;
    }

    const overviewTimer = window.setInterval(() => {
      triggerOverviewPoll();
    }, 8000);
    const pollMs = hasActiveJobs ? 2000 : 4000;
    const jobTimer = window.setInterval(() => {
      triggerJobPoll();
    }, pollMs);

    return () => {
      window.clearInterval(overviewTimer);
      window.clearInterval(jobTimer);
    };
  }, [authRequired, isVisible, hasConfig, hasActiveJobs, triggerOverviewPoll, triggerJobPoll]);

  useEffect(() => {
    if (!authRequired && isVisible && hasConfig) {
      triggerJobPoll();
    }
  }, [activeTab, authRequired, isVisible, hasConfig, triggerJobPoll]);

  useEffect(() => {
    syncSseConnection(!authRequired);
    return () => {
      syncSseConnection(false);
    };
  }, [authRequired]);

  const handleJobControl = useCallback(
    async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
      if (action === 'cancel') {
        const ok = await confirmDialog({
          title: '停止后台任务',
          message: `确认停止「${job.target_name}」的${job.action_label}吗？\n\n已完成的进度会安全保留，不会破坏现有数据。`,
          confirmLabel: '确认停止',
          danger: true,
        });
        if (!ok) {
          return;
        }
      }
      try {
        if (action === 'pause') {
          await api.pauseJob(job.id);
          notify('info', `已暂停「${job.target_name}」`);
        } else if (action === 'resume') {
          await api.resumeJob(job.id);
          notify('info', `已继续「${job.target_name}」`);
        } else {
          await api.cancelJob(job.id);
          notify('info', `正在安全停止「${job.target_name}」...`);
        }
        triggerJobPoll();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    },
    [confirmDialog, notify, triggerJobPoll]
  );

  const handleSaveConfig = async (next: AppConfig) => {
    const saved = await api.saveConfig(next);
    setConfig(saved);
    await refreshOverview();
  };

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoginErr('');
    try {
      await api.login(loginUser, loginPass);
      setLoginPass('');
      setAuthRequired(false);
      await loadBootstrap();
    } catch (err: unknown) {
      setLoginErr(getErrorMessage(err, '登录失败'));
    }
  };

  const handleLogout = async () => {
    try {
      await api.logout();
    } catch {
      // Clear client auth state even if the session was already invalidated
    } finally {
      syncSseConnection(false);
      setAuthRequired(true);
    }
  };

  if (authRequired) {
    return (
      <div className="h-dvh flex items-center justify-center surface-canvas p-4">
        <form
          onSubmit={handleLogin}
          className="w-full max-w-sm rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter"
        >
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-blue-600 text-white shadow-sm shadow-blue-600/20">
              <Lock className="h-4 w-4" />
            </div>
            <div>
              <div className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
                StrmFlow 登录
              </div>
              <div className="text-[11px] text-ink-muted">
                请输入管理员凭据以继续
              </div>
            </div>
          </div>
          {loginErr && (
            <div className="rounded-lg border border-red-200/80 dark:border-red-900/60 bg-red-50/80 dark:bg-red-950/40 px-3 py-2 text-xs text-red-600 dark:text-red-300">
              {loginErr}
            </div>
          )}
          <div className="space-y-3">
            <div>
              <label
                htmlFor={loginUserId}
                className="block text-xs font-medium text-slate-700 dark:text-zinc-300 mb-1"
              >
                用户名
              </label>
              <input
                id={loginUserId}
                value={loginUser}
                onChange={(e) => setLoginUser(e.target.value)}
                placeholder="用户名"
                autoComplete="username"
                className={inputCls}
              />
            </div>
            <div>
              <label
                htmlFor={loginPassId}
                className="block text-xs font-medium text-slate-700 dark:text-zinc-300 mb-1"
              >
                密码
              </label>
              <input
                id={loginPassId}
                type="password"
                value={loginPass}
                onChange={(e) => setLoginPass(e.target.value)}
                placeholder="密码"
                autoComplete="current-password"
                className={inputCls}
              />
            </div>
          </div>
          <button type="submit" className={`${btnPrimaryCls} w-full`}>
            登录
          </button>
        </form>
      </div>
    );
  }

  const navGroups: {
    group: string;
    items: {
      key: ModuleTabKey;
      label: string;
      icon: React.ComponentType<{ className?: string }>;
      badge?: number;
    }[];
  }[] = [
    {
      group: '概览',
      items: [{ key: 'dashboard', label: '仪表盘', icon: LayoutDashboard }],
    },
    {
      group: '网盘管理',
      items: [
        { key: 'accounts', label: '账号授权', icon: KeyRound, badge: accounts.length },
        { key: 'drives', label: '网盘与目录树', icon: HardDrive, badge: drives.length },
        { key: 'files', label: '文件管理', icon: FolderOpen },
      ],
    },
    {
      group: 'STRM 同步',
      items: [
        { key: 'tasks', label: '同步任务', icon: FolderSync, badge: tasks.length },
        { key: 'workflows', label: '工作流编排', icon: Workflow },
        {
          key: 'records',
          label: '执行记录',
          icon: History,
          badge: approvals.length > 0 ? approvals.length : undefined,
        },
      ],
    },
    {
      group: '服务联动',
      items: [
        { key: 'storage', label: '挂载与缓存', icon: Server },
        { key: 'emby', label: '媒体服务器', icon: Tv },
        { key: 'notify', label: '消息与 Webhook', icon: Bell },
      ],
    },
    {
      group: '系统',
      items: [
        { key: 'settings', label: '系统设置', icon: Settings },
        { key: 'logs', label: '运行日志', icon: Terminal },
      ],
    },
  ];

  const activeNav = navGroups
    .flatMap((g) => g.items.map((item) => ({ group: g.group, ...item })))
    .find((i) => i.key === activeTab);

  const renderSidebarBody = (scope: 'desktop' | 'mobile', onSelectTab?: () => void) => (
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
          <span className="rounded-md border border-border-badge bg-surface-badge px-2 py-0.5 font-mono text-[11px] leading-tight text-ink-badge">
            v0.2.0
          </span>
          {onSelectTab && (
            <Dialog.Close asChild>
              <button
                type="button"
                aria-label="关闭导航菜单"
                className="inline-flex items-center justify-center h-11 w-11 lg:h-7 lg:w-7 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-colors duration-150"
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
                          navigateTab(item.key);
                          onSelectTab?.();
                        }}
                        className={`group relative w-full flex items-center justify-between rounded-lg px-3 min-h-[44px] lg:min-h-0 py-2.5 lg:py-2 text-[13.5px] leading-none transition-all duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 active:scale-[0.99] ${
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
        <div className="flex items-center gap-1.5 text-[11px] leading-none text-ink-muted font-mono tabular-nums">
          <Database className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
          <span className="truncate">
            已索引 {(overview?.total_indexed_nodes ?? 0).toLocaleString()} 节点
          </span>
        </div>
      </div>
    </>
  );

  const errorToasts = toasts.filter((t) => t.type === 'error');
  const politeToasts = toasts.filter((t) => t.type !== 'error');

  const renderToastItem = (t: ToastMsg) => (
    <div
      key={t.id}
      className={`pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-[13px] shadow-popover backdrop-blur-md ${
        t.closing ? 'animate-toast-out' : 'animate-toast-in'
      } ${
        t.type === 'error'
          ? 'bg-red-50/95 dark:bg-red-950/90 border-red-200/90 dark:border-red-800/80 text-red-700 dark:text-red-200'
          : t.type === 'success'
          ? 'bg-emerald-50/95 dark:bg-emerald-950/90 border-emerald-200/90 dark:border-emerald-800/80 text-emerald-700 dark:text-emerald-200'
          : 'bg-white/95 dark:bg-zinc-900/95 border-slate-200/90 dark:border-zinc-700/90 text-slate-800 dark:text-zinc-100'
      }`}
    >
      {t.type === 'error' ? (
        <AlertCircle
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-red-500 dark:text-red-400"
        />
      ) : t.type === 'success' ? (
        <CheckCircle2
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400"
        />
      ) : (
        <Info
          aria-hidden="true"
          className="h-4 w-4 shrink-0 mt-0.5 text-blue-600 dark:text-blue-400"
        />
      )}
      <span className="flex-1 min-w-0 leading-snug">{t.text}</span>
      <button
        type="button"
        aria-label="关闭通知"
        onClick={() => dismissToast(t.id)}
        className="shrink-0 inline-flex items-center justify-center min-h-[44px] min-w-[44px] -my-2 -mr-2 lg:min-h-0 lg:min-w-0 lg:my-0 lg:mr-0 rounded lg:p-0.5 opacity-60 hover:opacity-100 transition-opacity"
      >
        <X className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>
  );

  return (
    <div className="h-dvh w-full max-w-full overflow-x-hidden overflow-y-hidden flex surface-canvas text-slate-900 dark:text-zinc-100">
      {/* 跳转至主内容（键盘焦点可见） */}
      <a
        href="#main-content"
        onClick={(e) => {
          e.preventDefault();
          mainRef.current?.focus();
          mainRef.current?.scrollIntoView?.({ block: 'start' });
        }}
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[80] focus:rounded-lg focus:bg-blue-600 focus:px-3.5 focus:py-2 focus:text-xs focus:font-semibold focus:text-white focus:shadow-popover focus:outline-none focus:ring-2 focus:ring-blue-400 focus:ring-offset-2 dark:focus:ring-offset-zinc-900"
      >
        跳至主内容
      </a>

      {/* 后台任务状态变更播报器（常驻挂载，不播报 1 秒计时器） */}
      <div
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-testid="job-status-announcer"
        className="sr-only"
      >
        {jobAnnouncement}
      </div>

      {/* 右上角提示（常驻挂载 alert 与 status 实时区域） */}
      <div className="fixed top-4 right-4 sm:right-6 z-[70] flex flex-col gap-2 w-[calc(100vw-2rem)] max-w-sm pointer-events-none">
        <div
          role="alert"
          aria-live="assertive"
          aria-atomic="false"
          data-testid="toast-alert-region"
          className={errorToasts.length > 0 ? 'flex flex-col gap-2' : ''}
        >
          {errorToasts.map(renderToastItem)}
        </div>
        <div
          role="status"
          aria-live="polite"
          aria-atomic="false"
          data-testid="toast-status-region"
          className={politeToasts.length > 0 ? 'flex flex-col gap-2' : ''}
        >
          {politeToasts.map(renderToastItem)}
        </div>
      </div>

      {/* 左侧固定导航栏（桌面端） */}
      <aside className="hidden lg:flex w-60 shrink-0 h-full border-r border-slate-200/85 dark:border-zinc-800/90 surface-sidebar flex-col">
        {renderSidebarBody('desktop')}
      </aside>

      {/* 移动端侧边抽屉导航（Radix Dialog 焦点锁定 + 平滑进出场动画） */}
      <Dialog.Root open={mobileNavOpen} onOpenChange={setMobileNavOpen}>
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
            {renderSidebarBody('mobile', () => setMobileNavOpen(false))}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      {/* 右侧工作区 */}
      <div className="flex-1 flex flex-col min-w-0 h-full">
        <header className="h-[56px] shrink-0 border-b border-slate-200/85 dark:border-zinc-800/90 surface-header px-3 sm:px-6 flex items-center justify-between gap-2 sm:gap-3">
          <div className="flex items-center gap-2 min-w-0">
            <button
              ref={mobileMenuBtnRef}
              type="button"
              aria-label="打开导航菜单"
              aria-expanded={mobileNavOpen}
              aria-controls="mobile-nav-drawer"
              onClick={() => setMobileNavOpen(true)}
              className="lg:hidden inline-flex items-center justify-center h-11 w-11 -ml-1 rounded-xl text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800 active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-150 shrink-0"
            >
              <Menu className="h-5 w-5" aria-hidden="true" />
            </button>
            <div className="flex items-center gap-2 text-sm leading-none min-w-0">
              <div
                aria-hidden="true"
                className="lg:hidden flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-gradient-to-b from-blue-500 to-blue-600 text-white shadow-sm shadow-blue-600/20"
              >
                <Layers className="h-4 w-4" />
              </div>
              <span className="hidden lg:inline text-ink-muted">
                {activeNav?.group}
              </span>
              <span aria-hidden="true" className="hidden lg:inline text-ink-subtle">/</span>
              <h1 className="text-[15px] lg:text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100 truncate">
                {activeNav?.label}
              </h1>
            </div>
          </div>

          <div className="flex items-center gap-1.5 sm:gap-2.5 shrink-0">
            {approvals.length > 0 && (
              <button
                type="button"
                aria-label={`待确认删除 (${approvals.length})`}
                onClick={() => setShowApprovalsModal(true)}
                className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-full border border-amber-300/90 dark:border-amber-700/80 bg-amber-50/90 dark:bg-amber-950/60 px-2.5 sm:px-3 text-xs leading-none font-medium text-amber-700 dark:text-amber-300 hover:bg-amber-100 dark:hover:bg-amber-900/60 active:scale-[0.98] transition-all duration-150"
              >
                <ShieldAlert className="h-3.5 w-3.5 shrink-0" />
                <span className="hidden sm:inline">待确认删除</span>
                <span className="rounded-full bg-amber-600 text-white px-1.5 py-0.5 font-mono text-[10px] leading-none tabular-nums">
                  {approvals.length}
                </span>
              </button>
            )}

            <div className="hidden md:flex items-center gap-3 rounded-lg surface-subtle border border-slate-200/80 dark:border-zinc-800 px-3 py-1.5 text-xs leading-none text-ink-muted tabular-nums">
              <span>
                网盘 <b className="font-mono text-slate-800 dark:text-zinc-100">{drives.length}</b>
              </span>
              <span aria-hidden="true" className="text-ink-subtle">|</span>
              <span>
                任务{' '}
                <b className="font-mono text-slate-800 dark:text-zinc-100">
                  {overview?.enabled_tasks ?? 0}/{tasks.length}
                </b>
              </span>
              <span aria-hidden="true" className="text-ink-subtle">|</span>
              <span>
                运行 <b className="font-mono text-slate-800 dark:text-zinc-100">{overview?.uptime_display || '-'}</b>
              </span>
            </div>

            <button
              type="button"
              onClick={() => setDark((d) => !d)}
              aria-label={dark ? '切换浅色主题' : '切换深色主题'}
              className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-xl lg:rounded-lg border border-slate-200/90 dark:border-zinc-700/90 bg-white dark:bg-zinc-800/80 px-3 text-xs leading-none font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-700/80 active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 transition-all duration-150"
            >
              {dark ? <Sun className="h-3.5 w-3.5 text-amber-400" /> : <Moon className="h-3.5 w-3.5 text-ink-muted" />}
              <span>{dark ? '浅色' : '深色'}</span>
            </button>

            {config?.auth.enabled && (
              <button
                type="button"
                aria-label="退出登录"
                onClick={() => {
                  void handleLogout();
                }}
                className="inline-flex items-center justify-center gap-1.5 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-xl lg:rounded-lg border border-slate-200/90 dark:border-zinc-700/90 bg-white dark:bg-zinc-800/80 px-2.5 sm:px-3 text-xs leading-none font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-700/80 active:scale-[0.97] transition-all duration-150"
              >
                <LogOut className="h-3.5 w-3.5" />
                <span className="hidden sm:inline">退出</span>
              </button>
            )}
          </div>
        </header>

        {activeJobs.length > 0 && (
          <section
            aria-label="后台运行任务"
            className="shrink-0 border-b border-blue-200/80 dark:border-blue-900/60 bg-blue-50/85 dark:bg-blue-950/45 px-4 sm:px-6 py-2 animate-tab-enter"
          >
            <div className="flex flex-wrap items-center gap-x-5 gap-y-1.5 text-xs text-blue-800 dark:text-blue-200">
              {activeJobs.map((job) => {
                const isPaused = job.state === 'paused';
                const isCancelling = job.state === 'cancelling';
                return (
                  <div key={job.id} className="inline-flex items-center gap-2">
                    {isPaused ? (
                      <Pause
                        aria-hidden="true"
                        className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400 shrink-0"
                      />
                    ) : (
                      <Loader2
                        aria-hidden="true"
                        className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400 shrink-0"
                      />
                    )}
                    <span className="font-semibold">{job.target_name}</span>
                    <span
                      className={`rounded-md px-1.5 py-0.5 text-[11px] font-medium ${
                        isPaused
                          ? 'bg-amber-100 dark:bg-amber-900/70 text-amber-800 dark:text-amber-200'
                          : 'bg-blue-100/90 dark:bg-blue-900/80 text-blue-700 dark:text-blue-200'
                      }`}
                    >
                      {isPaused ? '已暂停' : isCancelling ? '停止中' : job.action_label}
                    </span>
                    <span className="text-blue-700/90 dark:text-blue-300/90">{job.phase}</span>
                    <JobElapsedSec job={job} fetchedAt={jobsFetchedAt} />
                    {!isCancelling && job.can_pause && (
                      <button
                        type="button"
                        onClick={() => void handleJobControl(job, isPaused ? 'resume' : 'pause')}
                        className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md border border-blue-300/90 dark:border-blue-700 bg-white/85 dark:bg-zinc-900/85 px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300 hover:bg-white dark:hover:bg-zinc-800 active:scale-[0.97] transition-all duration-150"
                      >
                        {isPaused ? (
                          <>
                            <Play className="h-2.5 w-2.5" aria-hidden="true" /> 继续
                          </>
                        ) : (
                          <>
                            <Pause className="h-2.5 w-2.5" aria-hidden="true" /> 暂停
                          </>
                        )}
                      </button>
                    )}
                    {!isCancelling && job.can_cancel && (
                      <button
                        type="button"
                        onClick={() => void handleJobControl(job, 'cancel')}
                        className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md border border-red-200 dark:border-red-800/80 bg-white/85 dark:bg-zinc-900/85 px-2 lg:px-1.5 py-0.5 text-[11px] font-medium text-red-600 dark:text-red-300 hover:bg-red-50 dark:hover:bg-red-950/60 active:scale-[0.97] transition-all duration-150"
                      >
                        <Square className="h-2.5 w-2.5" aria-hidden="true" /> 停止
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          </section>
        )}

        <main
          ref={mainRef}
          id="main-content"
          tabIndex={-1}
          className="flex-1 min-w-0 overflow-y-auto px-4 sm:px-6 py-5 w-full focus:outline-none"
        >
          <div className="w-full">
          {!config ? (
            bootstrapError ? (
              <div className="mx-auto my-12 max-w-md rounded-xl border border-red-200/90 dark:border-red-900/60 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter">
                <div className="flex items-start gap-3">
                  <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400">
                    <AlertCircle className="h-5 w-5" />
                  </div>
                  <div className="min-w-0">
                    <h2 className="text-sm font-semibold text-slate-900 dark:text-zinc-100">
                      初始化加载失败
                    </h2>
                    <p className="mt-1 text-xs text-ink-muted leading-relaxed">
                      未能从后端获取应用配置，可能是服务正在重启、反向代理异常或网络连接中断。
                    </p>
                  </div>
                </div>
                <div className="rounded-lg border border-red-200/70 dark:border-red-900/50 bg-red-50/70 dark:bg-red-950/35 px-3 py-2 text-xs font-mono text-red-700 dark:text-red-300 break-words">
                  {bootstrapError}
                </div>
                <div className="flex items-center justify-end gap-2">
                  <button
                    type="button"
                    disabled={bootstrapping}
                    onClick={() => void loadBootstrap()}
                    className={btnPrimaryCls}
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${bootstrapping ? 'animate-spin' : ''}`} />
                    {bootstrapping ? '重试中...' : '重试'}
                  </button>
                </div>
              </div>
            ) : (
              <ViewSkeleton />
            )
          ) : (
            <Suspense fallback={<ViewSkeleton />}>
              <div key={activeTab} className="animate-view-enter">
              {activeTab === 'dashboard' && (
                <DashboardPanel
                  overview={overview}
                  config={config}
                  drives={drives}
                  tasks={tasks}
                  onNavigate={navigateTab}
                  onRefreshAll={refreshDashboard}
                  notify={notify}
                />
              )}
              {activeTab === 'accounts' && (
                <OAuthStudioPanel
                  config={config}
                  accounts={accounts}
                  pools={pools}
                  accountHealth={accountHealth}
                  accountDriveRoles={accountDriveRoles}
                  drives={drives}
                  activeJobs={activeJobs}
                  onTriggerJobPoll={triggerJobPoll}
                  onSaveConfig={handleSaveConfig}
                  onRefreshAll={refreshAccountsDomain}
                  notify={notify}
                />
              )}
              {activeTab === 'drives' && (
                <DrivesPanel
                  drives={drives}
                  accounts={accounts}
                  pools={pools}
                  accountDriveRoles={accountDriveRoles}
                  activeJobs={activeJobs}
                  jobsFetchedAt={jobsFetchedAt}
                  presetDupDriveId={presetDupDriveId}
                  onClearPresetDupDriveId={() => setPresetDupDriveId('')}
                  onRefreshAll={refreshDrivesDomain}
                  onTriggerJobPoll={triggerJobPoll}
                  onCreateTaskFromFolders={(driveId, selectedFolders) => {
                    setPresetTaskDraft(createEmptyTask(config, driveId, selectedFolders));
                    navigateTab('tasks');
                  }}
                  notify={notify}
                />
              )}
              {activeTab === 'files' && (
                <FileManagerPanel
                  tasks={tasks}
                  drives={drives}
                  onRefreshAll={refreshFilesDomain}
                  notify={notify}
                />
              )}
              {activeTab === 'tasks' && (
                <TasksPanel
                  tasks={tasks}
                  drives={drives}
                  pools={pools}
                  accounts={accounts}
                  config={config}
                  activeJobs={activeJobs}
                  presetDraft={presetTaskDraft}
                  onClearPresetDraft={() => setPresetTaskDraft(null)}
                  onOpenDriveDuplicates={(driveId) => {
                    setPresetDupDriveId(driveId);
                    navigateTab('drives');
                  }}
                  onRefreshAll={refreshTasksDomain}
                  onTriggerJobPoll={triggerJobPoll}
                  notify={notify}
                />
              )}
              {activeTab === 'workflows' && (
                <WorkflowsPanel
                  config={config}
                  drives={drives}
                  tasks={tasks}
                  onTriggerJobPoll={triggerJobPoll}
                  notify={notify}
                  onRegisterNavGuard={registerNavGuard}
                />
              )}
              {activeTab === 'records' && (
                <LogsCenterPanel
                  mode="records"
                  notify={notify}
                />
              )}
              {activeTab === 'storage' && (
                <StoragePanel
                  config={config}
                  onSaveConfig={handleSaveConfig}
                  notify={notify}
                />
              )}
              {activeTab === 'emby' && (
                <EmbyPluginPanel
                  config={config}
                  tasks={tasks}
                  onSaveConfig={handleSaveConfig}
                  notify={notify}
                />
              )}
              {activeTab === 'notify' && (
                <NotifyPipelinesPanel
                  config={config}
                  onSaveConfig={handleSaveConfig}
                  notify={notify}
                />
              )}
              {activeTab === 'settings' && (
                <SystemSettingsPanel
                  config={config}
                  onSaveConfig={handleSaveConfig}
                  notify={notify}
                />
              )}
              {activeTab === 'logs' && (
                <LogsCenterPanel
                  mode="logs"
                  notify={notify}
                />
              )}
              </div>
            </Suspense>
          )}
          </div>
        </main>
      </div>

      <Modal
        open={showApprovalsModal}
        title={`防炸库熔断 · 待确认删除 (${approvals.length})`}
        widthCls="max-w-2xl"
        onClose={() => !approvalBusyId && setShowApprovalsModal(false)}
          footer={
            <div className="flex w-full items-center justify-between gap-2">
              <span className="text-[11px] text-ink-muted">
                仅在净删除量触发保护阈值时挂起；确认无误可放行，误报可直接忽略。
              </span>
              <div className="flex items-center gap-2">
                {approvals.length > 1 && (
                  <button
                    type="button"
                    disabled={Boolean(approvalBusyId)}
                    onClick={async () => {
                      setApprovalBusyId('__all__');
                      try {
                        for (const b of approvals) {
                          await api.rejectBatch(b.id);
                        }
                        notify('info', `已忽略全部 ${approvals.length} 条待确认批次`);
                        setShowApprovalsModal(false);
                        await refreshApprovalsDomain();
                      } catch (e: unknown) {
                        notify('error', getErrorMessage(e));
                      } finally {
                        setApprovalBusyId('');
                      }
                    }}
                    className={btnDangerCls}
                  >
                    全部忽略
                  </button>
                )}
                <button
                  type="button"
                  disabled={Boolean(approvalBusyId)}
                  onClick={() => setShowApprovalsModal(false)}
                  className={btnSecondaryCls}
                >
                  关闭
                </button>
              </div>
            </div>
          }
        >
          {approvals.length === 0 ? (
            <div className="py-8 text-center text-xs text-ink-muted">暂无待确认的删除批次</div>
          ) : (
            <div className="space-y-3 max-h-[60vh] overflow-y-auto">
              {approvals.map((b) => {
                const allPaths = [
                  ...b.delete_folder_paths.map((p) => `[目录] ${p}`),
                  ...b.delete_strm_paths.map((p) => `[STRM] ${p}`),
                ];
                return (
                  <div
                    key={b.id}
                    className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3 space-y-2"
                  >
                    <div className="flex flex-wrap items-start justify-between gap-2">
                      <div>
                        <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                          {b.task_name}
                        </div>
                        <div className="mt-0.5 text-xs text-amber-700 dark:text-amber-300">
                          {b.reason}
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <button
                          type="button"
                          disabled={Boolean(approvalBusyId)}
                          onClick={async () => {
                            setApprovalBusyId(b.id);
                            try {
                              const rep = await api.approveBatch(b.id);
                              notify('success', `已放行删除 ${rep.strm_deleted} 个 STRM`);
                              await refreshApprovalsDomain();
                            } catch (e: unknown) {
                              notify('error', getErrorMessage(e));
                            } finally {
                              setApprovalBusyId('');
                            }
                          }}
                          className={btnPrimaryCls}
                        >
                          {approvalBusyId === b.id ? '执行中...' : '放行执行'}
                        </button>
                        <button
                          type="button"
                          disabled={Boolean(approvalBusyId)}
                          onClick={async () => {
                            setApprovalBusyId(b.id);
                            try {
                              await api.rejectBatch(b.id);
                              notify('info', '已忽略该批次');
                              await refreshApprovalsDomain();
                            } catch (e: unknown) {
                              notify('error', getErrorMessage(e));
                            } finally {
                              setApprovalBusyId('');
                            }
                          }}
                          className={btnDangerCls}
                        >
                          忽略
                        </button>
                      </div>
                    </div>
                    {allPaths.length > 0 && (
                      <details className="text-[11px] text-ink-muted">
                        <summary className="cursor-pointer hover:text-ink-primary">
                          查看拟删除路径明细 ({allPaths.length} 项)
                        </summary>
                        <div className="mt-1.5 max-h-36 overflow-y-auto rounded border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 p-2 font-mono text-[11px] space-y-0.5">
                          {allPaths.slice(0, 100).map((p, idx) => (
                            <div key={idx} className="break-all">
                              {p}
                            </div>
                          ))}
                          {allPaths.length > 100 && (
                            <div className="text-ink-muted">... 其余 {allPaths.length - 100} 项已省略</div>
                          )}
                        </div>
                      </details>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </Modal>
    </div>
  );
}
