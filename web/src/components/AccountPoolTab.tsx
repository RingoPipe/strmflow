import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  AlertTriangle,
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Copy,
  ExternalLink,
  FolderUp,
  KeyRound,
  Layers,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  ShieldOff,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  OrgGroupBrief,
  PoolScheduleStrategy,
  SaCleanupReport,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../types';
import { api } from '../api';
import { InvalidAccountAuditModal } from './AccountMaintenanceModals';
import { CleanupStageList, CleanupStepRows } from './CleanupStageList';
import { CopySaEmailsBox } from './SaAutoProvisionTab';
import {
  FormRow,
  Modal,
  Panel,
  Switch,
  Toolbar,
  UnderlineTabs,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  tableTdCls,
  tableThCls,
  textareaCls,
} from './UiPrimitives';

export interface PoolScalePreset {
  key: string;
  label: string;
  rangeLabel: string;
  concurrency: number;
  concurrencyRange: string;
  saRange: string;
  minSa: number;
  gcpProjects: string;
  eta: string;
}

export const POOL_SCALE_PRESETS: PoolScalePreset[] = [
  {
    key: 'small',
    label: '< 2 万',
    rangeLabel: '轻量盘 (< 2 万节点)',
    concurrency: 4,
    concurrencyRange: '3～4',
    saRange: '4～5 个',
    minSa: 4,
    gcpProjects: '1 个项目',
    eta: '10～18 秒',
  },
  {
    key: 'medium',
    label: '2～10 万',
    rangeLabel: '中盘 (2 万～10 万节点)',
    concurrency: 10,
    concurrencyRange: '6～10',
    saRange: '8～12 个',
    minSa: 8,
    gcpProjects: '1 个项目',
    eta: '25～55 秒',
  },
  {
    key: 'medium_large',
    label: '10～30 万',
    rangeLabel: '中大盘 (10 万～30 万节点)',
    concurrency: 14,
    concurrencyRange: '10～14',
    saRange: '15～20 个',
    minSa: 14,
    gcpProjects: '1 个项目',
    eta: '50 秒～1.8 分钟',
  },
  {
    key: 'large',
    label: '30～60 万',
    rangeLabel: '大盘 (30 万～60 万节点)',
    concurrency: 16,
    concurrencyRange: '16～20',
    saRange: '20～25 个',
    minSa: 18,
    gcpProjects: '1 个项目',
    eta: '1.4～2.5 分钟',
  },
  {
    key: 'xlarge',
    label: '60 万+',
    rangeLabel: '超大盘 (60 万～200 万+ 节点)',
    concurrency: 24,
    concurrencyRange: '20～32',
    saRange: '25～40 个',
    minSa: 24,
    gcpProjects: '1～2 个项目拆分',
    eta: '2.5～8 分钟',
  },
];

export function formatNodeScale(nodes: number): string {
  if (nodes >= 10_000) {
    return `${(nodes / 10_000).toFixed(1)} 万`;
  }
  return nodes.toLocaleString();
}

export function recommendPoolSizing(nodes: number): {
  preset: PoolScalePreset;
  adaptiveCap: number;
} {
  if (nodes <= 0) {
    return { preset: POOL_SCALE_PRESETS[2], adaptiveCap: 16 };
  }
  if (nodes < 20_000) {
    return { preset: POOL_SCALE_PRESETS[0], adaptiveCap: 4 };
  }
  if (nodes < 100_000) {
    const cap = Math.max(5, Math.min(10, Math.ceil(nodes / 6_000)));
    return { preset: POOL_SCALE_PRESETS[1], adaptiveCap: cap };
  }
  if (nodes < 300_000) {
    const cap = Math.max(10, Math.min(16, Math.ceil(nodes / 15_000)));
    return { preset: POOL_SCALE_PRESETS[2], adaptiveCap: cap };
  }
  if (nodes < 600_000) {
    return { preset: POOL_SCALE_PRESETS[3], adaptiveCap: 20 };
  }
  if (nodes < 1_200_000) {
    return { preset: POOL_SCALE_PRESETS[4], adaptiveCap: 24 };
  }
  return { preset: POOL_SCALE_PRESETS[4], adaptiveCap: 32 };
}

export function strategyLabel(s: PoolScheduleStrategy): string {
  switch (s) {
    case 'least_inflight':
      return '最小并发 + 健康度优先';
    case 'round_robin':
      return '轮询分发';
    case 'failover':
      return '主备故障转移';
    default:
      return s;
  }
}

export function HealthBadge({ health }: { health?: AccountHealthSnapshot }) {
  if (!health || health.status === 'healthy') {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-emerald-50 dark:bg-emerald-950/50 border border-emerald-200/80 dark:border-emerald-800/70 px-2 py-0.5 text-[11px] font-medium text-emerald-700 dark:text-emerald-300">
        <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
        健康
      </span>
    );
  }
  if (health.status === 'cooling') {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-amber-50 dark:bg-amber-950/50 border border-amber-200/80 dark:border-amber-800/70 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
        冷却中 {health.cooldown_remaining_secs}s
      </span>
    );
  }
  if (health.status === 'dead') {
    return (
      <span
        title={health.dead_reason || '凭据失效，请重新授权'}
        className="inline-flex items-center gap-1 rounded-full bg-red-50 dark:bg-red-950/50 border border-red-200/80 dark:border-red-800/70 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300"
      >
        授权失效
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1 rounded-full bg-slate-100 dark:bg-zinc-800 border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[11px] font-medium text-slate-500 dark:text-zinc-400">
      已禁用
    </span>
  );
}

export function driveRoleMeta(role?: AccountDriveRole): {
  label: string;
  cls: string;
  title: string;
} {
  if (!role) {
    return {
      label: '未检测',
      cls: 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-500 dark:text-zinc-400',
      title: '尚未检测该账号在目标网盘的权限，点击上方「检测网盘权限」即可识别',
    };
  }
  const checkedAt = role.checked_at ? new Date(role.checked_at).toLocaleString() : '';
  switch (role.role) {
    case 'manager':
      return {
        label: '管理员',
        cls: 'bg-purple-50 dark:bg-purple-950/50 border-purple-200/80 dark:border-purple-800/70 text-purple-700 dark:text-purple-300',
        title: `Google 共享盘管理员（完全读写/管理/去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'content_manager':
      return {
        label: '内容管理员',
        cls: 'bg-emerald-50 dark:bg-emerald-950/50 border-emerald-200/80 dark:border-emerald-800/70 text-emerald-700 dark:text-emerald-300',
        title: `Google 共享盘内容管理员（可读/上传/移动/回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'contributor':
      return {
        label: '贡献者',
        cls: 'bg-sky-50 dark:bg-sky-950/50 border-sky-200/80 dark:border-sky-800/70 text-sky-700 dark:text-sky-300',
        title: `Google 共享盘贡献者（可读/上传，不能移动或回收去重）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300',
        title: `Google 共享盘评论者（只读）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'viewer':
      return {
        label: '查看者',
        cls: 'bg-indigo-50 dark:bg-indigo-950/50 border-indigo-200/80 dark:border-indigo-800/70 text-indigo-700 dark:text-indigo-300',
        title: `Google 共享盘查看者（只读，适合全量拉树与并发拉元数据）${checkedAt ? ` · 检测于 ${checkedAt}` : ''}`,
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'bg-red-50 dark:bg-red-950/50 border-red-200/80 dark:border-red-800/70 text-red-700 dark:text-red-300',
        title: role.error || '该账号未加入此共享盘或无访问权限',
      };
    default:
      return {
        label: '检测失败',
        cls: 'bg-amber-50 dark:bg-amber-950/50 border-amber-200/80 dark:border-amber-800/70 text-amber-700 dark:text-amber-300',
        title: role.error || '权限探测请求异常',
      };
  }
}

export function DriveRoleBadge({
  role,
  readOnlyLock,
}: {
  role?: AccountDriveRole;
  readOnlyLock?: boolean;
}) {
  const m = driveRoleMeta(role);
  const cloudWritable = Boolean(role?.can_trash_move);
  return (
    <div className="inline-flex flex-wrap items-center gap-1">
      <span
        title={m.title}
        className={`inline-flex items-center rounded-full border px-2 py-0.5 text-[11px] font-medium ${m.cls}`}
      >
        {m.label}
      </span>
      {cloudWritable && readOnlyLock ? (
        <span
          title="云端已是内容管理员/管理员，但在 StrmFlow 开启了本地只读保护锁；如需参与云端去重或回传，请在账号管理关闭只读锁"
          className="inline-flex items-center rounded border border-amber-200 dark:border-amber-800/70 bg-amber-50/80 dark:bg-amber-950/40 px-1.5 py-0.5 text-[10px] font-medium text-amber-700 dark:text-amber-300"
        >
          本地只读锁
        </span>
      ) : cloudWritable && !readOnlyLock ? (
        <span className="inline-flex items-center rounded border border-emerald-200/80 dark:border-emerald-800/70 bg-emerald-50/60 dark:bg-emerald-950/30 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-300">
          可写入
        </span>
      ) : readOnlyLock ? (
        <span className="text-[10px] text-slate-400">只读锁</span>
      ) : null}
    </div>
  );
}

// ============================================================================
// 1. Account Pools & API Scheduler Tab
// ============================================================================

export function AccountPoolTab({
  accounts,
  pools,
  healthList,
  driveRoles = [],
  drives = [],
  onRefreshAll,
  notify,
}: {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  healthList: AccountHealthSnapshot[];
  driveRoles?: AccountDriveRole[];
  drives?: DriveRecord[];
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const healthMap = useMemo(() => {
    const m = new Map<string, AccountHealthSnapshot>();
    healthList.forEach((h) => m.set(h.account_id, h));
    return m;
  }, [healthList]);

  const roleMap = useMemo(() => {
    const m = new Map<string, AccountDriveRole>();
    driveRoles.forEach((r) => m.set(`${r.account_id}::${r.drive_id}`, r));
    return m;
  }, [driveRoles]);

  const accountMap = useMemo(() => {
    const m = new Map<string, GoogleAccount>();
    accounts.forEach((a) => m.set(a.id, a));
    return m;
  }, [accounts]);

  const [editingPool, setEditingPool] = useState<{
    id?: string;
    name: string;
    description: string;
    account_ids: string[];
    strategy: PoolScheduleStrategy;
    cooldown_base_secs: number;
  } | null>(null);
  const [saving, setSaving] = useState(false);
  const [testingPoolId, setTestingPoolId] = useState('');
  const [auditingPool, setAuditingPool] = useState<AccountPool | null>(null);
  const [probingRolesPoolId, setProbingRolesPoolId] = useState('');
  const [selectedRoleDriveByPool, setSelectedRoleDriveByPool] = useState<Record<string, string>>(
    {}
  );
  const [collapsedPools, setCollapsedPools] = useState<Record<string, boolean>>(() => {
    try {
      const raw = localStorage.getItem('strmflow_collapsed_pools');
      return raw ? (JSON.parse(raw) as Record<string, boolean>) : {};
    } catch {
      return {};
    }
  });

  const updateCollapsedPools = (updater: (prev: Record<string, boolean>) => Record<string, boolean>) => {
    setCollapsedPools((prev) => {
      const next = updater(prev);
      try {
        localStorage.setItem('strmflow_collapsed_pools', JSON.stringify(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  };

  const togglePoolCollapsed = (poolId: string) => {
    updateCollapsedPools((prev) => ({ ...prev, [poolId]: !prev[poolId] }));
  };

  const allCollapsed = pools.length > 0 && pools.every((p) => Boolean(collapsedPools[p.id]));
  const toggleAllPoolsCollapsed = () => {
    const nextVal = !allCollapsed;
    updateCollapsedPools((prev) => {
      const next = { ...prev };
      pools.forEach((p) => {
        next[p.id] = nextVal;
      });
      return next;
    });
  };
  const [copyEmailsModal, setCopyEmailsModal] = useState<{
    poolName: string;
    emails: string[];
  } | null>(null);
  const [loadingCopyPoolId, setLoadingCopyPoolId] = useState('');

  // Pool Shared Drive Auth / Full-Chain Cleanup Modal State
  const [authModalPool, setAuthModalPool] = useState<AccountPool | null>(null);
  const [authModalTab, setAuthModalTab] = useState<'grant' | 'cleanup'>('grant');
  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>('org_group');
  const [authOrgAccId, setAuthOrgAccId] = useState('');
  const [authGcpAccId, setAuthGcpAccId] = useState('');
  const [authGroupEmail, setAuthGroupEmail] = useState('');
  const [authDriveAdminId, setAuthDriveAdminId] = useState('');
  const [authDriveRole, setAuthDriveRole] = useState<'reader' | 'fileOrganizer' | 'contributor'>(
    'reader'
  );
  const [authDriveIds, setAuthDriveIds] = useState<string[]>([]);
  const [authBusy, setAuthBusy] = useState(false);
  const [authRunReport, setAuthRunReport] = useState<SaProvisionRunReport | null>(null);

  // Full-chain cleanup options & preview state
  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const [loadingOrgGroups, setLoadingOrgGroups] = useState(false);
  const [cleanRevokeDrive, setCleanRevokeDrive] = useState(true);
  const [cleanRemoveOrgMembers, setCleanRemoveOrgMembers] = useState(false);
  const [cleanDeleteOrgGroup, setCleanDeleteOrgGroup] = useState(false);
  const [cleanDeleteGcpSas, setCleanDeleteGcpSas] = useState(false);
  const [cleanDeleteLocalSas, setCleanDeleteLocalSas] = useState(false);
  const [cleanDeletePool, setCleanDeletePool] = useState(false);
  const [cleanupReport, setCleanupReport] = useState<SaCleanupReport | null>(null);
  const [cleanupRunMode, setCleanupRunMode] = useState<'preview' | 'execute' | null>(null);
  const [cleanupElapsedSec, setCleanupElapsedSec] = useState(0);
  const [cleanupLiveJob, setCleanupLiveJob] = useState<ActiveJob | null>(null);
  const cleanupResultRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!authBusy || !cleanupRunMode) {
      setCleanupLiveJob(null);
      return;
    }
    const startedAt = Date.now();
    setCleanupElapsedSec(0);
    const tickTimer = window.setInterval(() => {
      setCleanupElapsedSec(Math.max(0, Math.floor((Date.now() - startedAt) / 1000)));
    }, 500);
    const pollJob = async () => {
      try {
        const jobs = await api.listActiveJobs();
        const hit =
          jobs.find((j) => j.kind === 'sa_provision' && j.action_label.includes('清理')) ||
          jobs.find((j) => j.kind === 'sa_provision') ||
          null;
        setCleanupLiveJob(hit);
      } catch {
        // ignore transient poll errors
      }
    };
    void pollJob();
    const pollTimer = window.setInterval(() => {
      void pollJob();
    }, 1200);
    return () => {
      window.clearInterval(tickTimer);
      window.clearInterval(pollTimer);
    };
  }, [authBusy, cleanupRunMode]);

  // Delete Pool confirmation modal state
  const [deletingPool, setDeletingPool] = useState<AccountPool | null>(null);
  const [deletePoolIncludeLocalSas, setDeletePoolIncludeLocalSas] = useState(false);
  const [deletingPoolBusy, setDeletingPoolBusy] = useState(false);

  const oauthAccounts = useMemo(
    () => accounts.filter((a) => (a.auth_type || 'oauth') === 'oauth'),
    [accounts]
  );
  const defaultGcpAccId = useMemo(
    () => oauthAccounts.find((a) => (a.oauth_scopes || '').includes('cloud-platform'))?.id || '',
    [oauthAccounts]
  );
  const defaultOrgAccId = useMemo(
    () =>
      oauthAccounts.find((a) => {
        const sc = a.oauth_scopes || '';
        return sc.includes('admin.directory.group') || sc.includes('cloud-identity.groups');
      })?.id || '',
    [oauthAccounts]
  );
  const defaultDriveAdminAccId = useMemo(
    () =>
      oauthAccounts.find((a) => {
        const sc = a.oauth_scopes || '';
        return (
          (sc.includes('/auth/drive') && !sc.includes('drive.readonly')) ||
          (!sc && !a.read_only_lock)
        );
      })?.id ||
      oauthAccounts.find((a) => !a.read_only_lock)?.id ||
      '',
    [oauthAccounts]
  );
  const teamDrives = useMemo(
    () => drives.filter((d) => d.is_team_drive && d.drive_id !== 'root'),
    [drives]
  );

  const isFreeGroupEmailInput = authGroupEmail.trim().toLowerCase().endsWith('@googlegroups.com');
  const freeGroupManageUrl = useMemo(() => {
    const low = authGroupEmail.trim().toLowerCase();
    if (low.endsWith('@googlegroups.com')) {
      const prefix = low.slice(0, -'@googlegroups.com'.length);
      if (prefix) return `https://groups.google.com/g/${prefix}/members`;
    }
    return 'https://groups.google.com/my-groups';
  }, [authGroupEmail]);

  const handleOpenCopyEmails = async (pool: AccountPool) => {
    setLoadingCopyPoolId(pool.id);
    try {
      const res = await api.getPoolSaEmails(pool.id);
      if (res.emails.length === 0) {
        notify('info', `号池「${pool.name}」内没有 Service Account 成员`);
        return;
      }
      setCopyEmailsModal({ poolName: pool.name, emails: res.emails });
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setLoadingCopyPoolId('');
    }
  };

  const handleOpenAuthModal = (pool: AccountPool, initialTab: 'grant' | 'cleanup' = 'grant') => {
    setAuthModalPool(pool);
    setAuthModalTab(initialTab);
    setAuthMode(defaultOrgAccId ? 'org_group' : 'direct_sa');
    setAuthOrgAccId(defaultOrgAccId);
    setAuthGcpAccId(defaultGcpAccId);
    setAuthDriveAdminId(defaultDriveAdminAccId);
    setAuthGroupEmail('');
    setOrgGroups([]);
    setAuthRunReport(null);
    setCleanupReport(null);
    setCleanRevokeDrive(true);
    setCleanRemoveOrgMembers(false);
    setCleanDeleteOrgGroup(false);
    setCleanDeleteGcpSas(false);
    setCleanDeleteLocalSas(false);
    setCleanDeletePool(false);
    const bound = teamDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
    setAuthDriveIds(bound.length > 0 ? bound : teamDrives.map((d) => d.drive_id));
  };

  const handleLoadOrgGroups = async (accId: string) => {
    if (!accId) {
      notify('error', '请先选择域名群组管理员账号（角色 C）');
      return;
    }
    setLoadingOrgGroups(true);
    try {
      const list = await api.listOrgGroups(accId);
      setOrgGroups(list);
      if (list.length === 0) {
        notify('info', '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）');
      } else {
        notify('success', `已读取 ${list.length} 个域名群组`);
      }
    } catch (e: any) {
      notify('error', e.message || '读取域名群组失败');
    } finally {
      setLoadingOrgGroups(false);
    }
  };

  const handleRunPoolGrant = async () => {
    if (!authModalPool) return;
    if (authMode === 'direct_sa') {
      if (!authDriveAdminId) {
        notify('error', '直加 SA 模式请选择共享盘管理员 OAuth 账号');
        return;
      }
      if (authDriveIds.length === 0) {
        notify('error', '请至少勾选 1 个目标共享盘');
        return;
      }
    }
    if (authMode === 'org_group' && (!authOrgAccId || !authGroupEmail.trim())) {
      notify('error', '域名组织群组模式请选择域名群组管理员并填写群组邮箱');
      return;
    }
    setAuthBusy(true);
    setAuthRunReport(null);
    try {
      const res = await api.runSaProvision({
        generate_sas: false,
        pool_id: authModalPool.id,
        auth_mode: authMode,
        org_group_account_id: authMode === 'org_group' ? authOrgAccId : '',
        group_email: authGroupEmail.trim(),
        create_group_if_missing: true,
        drive_admin_account_id: authDriveAdminId,
        drive_ids: authDriveAdminId ? authDriveIds : [],
        drive_role: authDriveRole,
        grant_group_to_drives: Boolean(authDriveAdminId && authDriveIds.length > 0),
      });
      setAuthRunReport(res);
      await onRefreshAll();
      notify(
        res.errors.length === 0 ? 'success' : 'info',
        res.errors.length === 0
          ? '号池授权操作完成，并已自动刷新权限缓存'
          : `操作结束，含 ${res.errors.length} 条告警或错误`
      );
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setAuthBusy(false);
    }
  };

  const handleRunPoolCleanup = async (dryRun: boolean) => {
    if (!authModalPool) return;
    const anyStage =
      cleanRevokeDrive ||
      cleanRemoveOrgMembers ||
      cleanDeleteOrgGroup ||
      cleanDeleteGcpSas ||
      cleanDeleteLocalSas ||
      cleanDeletePool;
    if (!anyStage) {
      notify('error', '请至少勾选 1 个清理阶段');
      return;
    }
    if (cleanRevokeDrive) {
      if (!authDriveAdminId) {
        notify('error', '阶段 1（共享盘收回）请选择共享盘管理员账号');
        return;
      }
      if (authDriveIds.length === 0) {
        notify('error', '阶段 1（共享盘收回）请至少勾选 1 个目标共享盘');
        return;
      }
    }
    if ((cleanRemoveOrgMembers || cleanDeleteOrgGroup) && !isFreeGroupEmailInput) {
      if (!authOrgAccId || !authGroupEmail.trim()) {
        notify('error', '阶段 2（域名群组清理）请选择角色 C 管理员并填写群组邮箱');
        return;
      }
    }
    if (cleanDeleteGcpSas && !authGcpAccId) {
      notify('error', '阶段 3（GCP 云端 SA 清理）请选择角色 A（GCP 建号账号）');
      return;
    }
    if (!dryRun && (!cleanupReport || !cleanupReport.dry_run || cleanupReport.total_matched === 0)) {
      notify('error', '请先执行 Dry-Run 预览并核对匹配清单');
      return;
    }

    setAuthBusy(true);
    setCleanupRunMode(dryRun ? 'preview' : 'execute');
    try {
      const res = await api.cleanupSaProvision({
        dry_run: dryRun,
        pool_id: authModalPool.id,
        revoke_drive_permissions: cleanRevokeDrive,
        drive_admin_account_id: cleanRevokeDrive ? authDriveAdminId : '',
        drive_ids: cleanRevokeDrive ? authDriveIds : [],
        group_email: authGroupEmail.trim(),
        remove_from_org_group: !isFreeGroupEmailInput && cleanRemoveOrgMembers,
        delete_org_group: !isFreeGroupEmailInput && cleanDeleteOrgGroup,
        org_group_account_id:
          !isFreeGroupEmailInput && (cleanRemoveOrgMembers || cleanDeleteOrgGroup)
            ? authOrgAccId
            : '',
        delete_gcp_sas: cleanDeleteGcpSas,
        gcp_account_id: cleanDeleteGcpSas ? authGcpAccId : '',
        delete_local_sas: cleanDeleteLocalSas,
        delete_pool: cleanDeletePool,
      });
      setCleanupReport(res);
      window.setTimeout(() => {
        cleanupResultRef.current?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      }, 60);
      if (dryRun) {
        notify('info', `Dry-Run 预览完成：共匹配 ${res.total_matched} 项待清理（尚未改动任何数据）`);
      } else {
        await onRefreshAll();
        notify(
          res.errors.length === 0 ? 'success' : 'info',
          res.errors.length === 0
            ? `清理完成：共执行 ${res.total_executed} / ${res.total_matched} 项`
            : `清理结束：已执行 ${res.total_executed} 项，含 ${res.errors.length} 条告警或错误`
        );
        if (res.pool_deleted) {
          setAuthModalPool(null);
        }
      }
    } catch (e: any) {
      notify('error', e.message || '清理执行失败');
    } finally {
      setAuthBusy(false);
      setCleanupRunMode(null);
    }
  };

  const handleConfirmDeletePool = async () => {
    if (!deletingPool) return;
    setDeletingPoolBusy(true);
    try {
      const res = await api.deletePool(deletingPool.id, deletePoolIncludeLocalSas);
      const extra = deletePoolIncludeLocalSas
        ? `，已同步删除 ${res.deleted_sa_count ?? 0} 个本地 SA 记录`
        : '（池内账号记录已保留）';
      notify('info', `已删除号池「${deletingPool.name}」${extra}`);
      setDeletingPool(null);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '删除号池失败');
    } finally {
      setDeletingPoolBusy(false);
    }
  };
  const [testReports, setTestReports] = useState<
    Record<
      string,
      {
        total: number;
        ok_count: number;
        results: {
          account_id: string;
          name: string;
          email: string;
          ok: boolean;
          latency_ms: number;
          message: string;
        }[];
      }
    >
  >({});

  const openNewPool = () => {
    setEditingPool({
      name: '',
      description: '',
      account_ids: accounts.filter((a) => a.enabled !== false).map((a) => a.id),
      strategy: 'least_inflight',
      cooldown_base_secs: 15,
    });
  };

  const handleSavePool = async () => {
    if (!editingPool || !editingPool.name.trim()) {
      notify('error', '请填写号池名称');
      return;
    }
    setSaving(true);
    try {
      await api.savePool({
        ...editingPool,
        name: editingPool.name.trim(),
        description: editingPool.description.trim(),
      });
      notify('success', `号池「${editingPool.name.trim()}」已保存`);
      setEditingPool(null);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '保存号池失败');
    } finally {
      setSaving(false);
    }
  };

  const handleTestPool = async (poolId: string) => {
    setTestingPoolId(poolId);
    try {
      const res = await api.testPoolAccounts(poolId);
      setTestReports((prev) => ({ ...prev, [poolId]: res }));
      updateCollapsedPools((prev) => (prev[poolId] ? { ...prev, [poolId]: false } : prev));
      if (res.ok_count === res.total) {
        notify('success', `测活完成：${res.ok_count} / ${res.total} 个账号令牌签发正常`);
      } else {
        notify('error', `测活完成：正常 ${res.ok_count}，异常 ${res.total - res.ok_count}`);
      }
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '批量测活失败');
    } finally {
      setTestingPoolId('');
    }
  };

  const handleResetPoolHealth = async (pool: AccountPool) => {
    try {
      await api.resetPoolHealth(pool.id);
      notify('info', `已重置「${pool.name}」内全部账号的冷却与异常状态`);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '重置失败');
    }
  };

  const handleProbePoolRoles = async (pool: AccountPool, targetDriveId = '') => {
    setProbingRolesPoolId(pool.id);
    try {
      const res = await api.probePoolRoles(pool.id, targetDriveId);
      const firstSum = res.summary_by_drive[0];
      const desc = firstSum
        ? `${firstSum.drive_name}：管理员 ${firstSum.manager} · 内容管理员 ${firstSum.content_manager} · 查看者 ${firstSum.viewer}${
            firstSum.no_access > 0 ? ` · 无权限 ${firstSum.no_access}` : ''
          }`
        : `已检测 ${res.drives_probed} 个网盘`;
      notify(
        'success',
        `权限检测完成（${res.drives_probed} 盘）：${desc}`
      );
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '检测网盘权限失败');
    } finally {
      setProbingRolesPoolId('');
    }
  };

  const toggleMember = (aid: string) => {
    if (!editingPool) return;
    const exists = editingPool.account_ids.includes(aid);
    setEditingPool({
      ...editingPool,
      account_ids: exists
        ? editingPool.account_ids.filter((x) => x !== aid)
        : [...editingPool.account_ids, aid],
    });
  };

  return (
    <div className="space-y-4">
      <Toolbar
        left={
          <span className="text-xs text-slate-500 dark:text-zinc-400">
            已创建 <b>{pools.length}</b> 个号池分组 ·
            号池仅管理账号与调度策略，拉树并发按各网盘在「网盘与目录树」中自动探顶锁定或手动配置
          </span>
        }
        right={
          <div className="flex items-center gap-2">
            {pools.length > 0 && (
              <button
                type="button"
                onClick={toggleAllPoolsCollapsed}
                className={btnSecondaryCls}
                title={allCollapsed ? '展开全部号池分组' : '折叠全部号池分组'}
              >
                {allCollapsed ? (
                  <>
                    <ChevronsUpDown className="h-3.5 w-3.5" /> 全部展开
                  </>
                ) : (
                  <>
                    <ChevronsDownUp className="h-3.5 w-3.5" /> 全部折叠
                  </>
                )}
              </button>
            )}
            <button
              type="button"
              onClick={() => void onRefreshAll()}
              className={btnSecondaryCls}
            >
              <RefreshCw className="h-3.5 w-3.5" /> 刷新状态
            </button>
            <button type="button" onClick={openNewPool} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" /> 新建号池
            </button>
          </div>
        }
      />

      {pools.length === 0 ? (
        <Panel>
          <div className="py-10 text-center space-y-2">
            <Layers className="h-8 w-8 mx-auto text-slate-300 dark:text-zinc-600" />
            <div className="text-sm font-medium text-slate-700 dark:text-zinc-300">
              暂未配置号池分组
            </div>
            <p className="text-xs text-slate-500 dark:text-zinc-400 max-w-md mx-auto">
              可将多个 OAuth 或 Service Account 账号编入同一个号池并绑定到共享盘，实现单号独立限流、全量拉树时间分片并发加速及 429/403 自动故障切换。
            </p>
            <div className="pt-2">
              <button type="button" onClick={openNewPool} className={btnPrimaryCls}>
                <Plus className="h-3.5 w-3.5" /> 创建第一个号池
              </button>
            </div>
          </div>
        </Panel>
      ) : (
        <div className="space-y-4">
          {pools.map((pool) => {
            const members = pool.account_ids
              .map((aid) => accountMap.get(aid))
              .filter(Boolean) as GoogleAccount[];
            const healthyCount = members.filter(
              (m) => (healthMap.get(m.id)?.status || 'healthy') === 'healthy' && m.enabled !== false
            ).length;
            const report = testReports[pool.id];
            const boundDrives = drives.filter((d) => d.pool_id === pool.id);
            const selectableDrives = boundDrives.length > 0 ? boundDrives : drives;
            const activeRoleDriveId =
              selectedRoleDriveByPool[pool.id] || selectableDrives[0]?.drive_id || '';
            const activeRoleDrive = drives.find((d) => d.drive_id === activeRoleDriveId);

            // Compute role breakdown for activeRoleDrive
            let roleMgr = 0;
            let roleCm = 0;
            let roleContrib = 0;
            let roleViewer = 0;
            let roleNoAccess = 0;
            let roleUnknown = 0;
            let writableUnlocked = 0;
            let cloudWritableLocked = 0;
            for (const m of members) {
              const r = activeRoleDriveId
                ? roleMap.get(`${m.id}::${activeRoleDriveId}`)
                : undefined;
              if (!r) {
                roleUnknown++;
              } else {
                if (r.role === 'manager') roleMgr++;
                else if (r.role === 'content_manager') roleCm++;
                else if (r.role === 'contributor') roleContrib++;
                else if (r.role === 'viewer' || r.role === 'commenter') roleViewer++;
                else if (r.role === 'no_access') roleNoAccess++;
                else roleUnknown++;
                if (r.can_trash_move) {
                  if (m.enabled !== false && !m.read_only_lock) writableUnlocked++;
                  else if (m.read_only_lock) cloudWritableLocked++;
                }
              }
            }
            const maxBoundNodes = boundDrives.reduce(
              (acc, d) => Math.max(acc, d.total_nodes || 0),
              0
            );
            const poolRec = maxBoundNodes > 0 ? recommendPoolSizing(maxBoundNodes) : null;
            const isCollapsed = Boolean(collapsedPools[pool.id]);

            return (
              <Panel
                key={pool.id}
                noPad
                collapsed={isCollapsed}
                title={
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => togglePoolCollapsed(pool.id)}
                      aria-expanded={!isCollapsed}
                      title={isCollapsed ? '点击展开号池成员明细' : '点击折叠号池成员明细'}
                      className="inline-flex items-center gap-1.5 rounded-md -ml-1.5 px-1.5 py-0.5 text-left hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors"
                    >
                      {isCollapsed ? (
                        <ChevronRight className="h-4 w-4 text-slate-400 shrink-0" />
                      ) : (
                        <ChevronDown className="h-4 w-4 text-slate-400 shrink-0" />
                      )}
                      <span className="font-semibold text-slate-900 dark:text-zinc-100">
                        {pool.name}
                      </span>
                    </button>
                    <span className="rounded-full bg-blue-50 dark:bg-blue-950/50 border border-blue-200/80 dark:border-blue-800/70 px-2 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300">
                      {strategyLabel(pool.strategy)}
                    </span>
                    <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-mono text-slate-600 dark:text-zinc-300">
                      可用 {healthyCount}/{members.length} · 冷却基准 {pool.cooldown_base_secs}s
                    </span>
                    {boundDrives.length > 0 && (
                      <span
                        title={
                          poolRec
                            ? `已绑定 ${boundDrives.length} 个网盘（最大约 ${formatNodeScale(maxBoundNodes)} 节点）`
                            : `已绑定 ${boundDrives.length} 个网盘`
                        }
                        className="rounded-full bg-indigo-50 dark:bg-indigo-950/50 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 text-[11px] text-indigo-700 dark:text-indigo-300"
                      >
                        已绑 {boundDrives.length} 盘
                        {maxBoundNodes > 0 ? ` · 最大 ${formatNodeScale(maxBoundNodes)} 节点` : ''}
                      </span>
                    )}
                    {isCollapsed && (
                      <span className="text-[11px] font-normal text-slate-400 dark:text-zinc-500">
                        已折叠
                      </span>
                    )}
                    {!isCollapsed && pool.description && (
                      <span className="text-xs font-normal text-slate-500 dark:text-zinc-400">
                        {pool.description}
                      </span>
                    )}
                  </div>
                }
                right={
                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      disabled={
                        probingRolesPoolId === pool.id ||
                        members.length === 0 ||
                        drives.length === 0
                      }
                      onClick={() => void handleProbePoolRoles(pool)}
                      title="实时向 Google Drive API 查询每个成员在绑定网盘中的角色（管理员 / 内容管理员 / 贡献者 / 查看者 / 无权限）"
                      className={btnGhostCls}
                    >
                      {probingRolesPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5 text-indigo-600" />
                      )}
                      检测网盘权限
                    </button>
                    <button
                      type="button"
                      disabled={members.length === 0}
                      onClick={() => handleOpenAuthModal(pool, 'grant')}
                      title="对该号池执行 3 模式批量授权，或打开全链路安全清理（收回共享盘权限 / 清理域名群组 / 删除 GCP 云端 SA / 清理本地记录）"
                      className={btnGhostCls}
                    >
                      <KeyRound className="h-3.5 w-3.5 text-purple-600" />
                      授权与清理
                    </button>
                    <button
                      type="button"
                      disabled={loadingCopyPoolId === pool.id || members.length === 0}
                      onClick={() => void handleOpenCopyEmails(pool)}
                      title="按 Google 免费群组上限每批 10 个导出并一键复制本号池内全部 SA 邮箱"
                      className={btnGhostCls}
                    >
                      {loadingCopyPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Copy className="h-3.5 w-3.5 text-sky-600" />
                      )}
                      复制 SA 邮箱
                    </button>
                    <button
                      type="button"
                      disabled={testingPoolId === pool.id || members.length === 0}
                      onClick={() => void handleTestPool(pool.id)}
                      className={btnGhostCls}
                    >
                      {testingPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Activity className="h-3.5 w-3.5 text-emerald-600" />
                      )}
                      批量测活
                    </button>
                    <button
                      type="button"
                      disabled={pool.account_ids.length === 0}
                      onClick={() => setAuditingPool(pool)}
                      className={btnGhostCls}
                      title="检测池内失效账号与悬空引用，支持预览后一键移出或清理"
                    >
                      <ShieldOff className="h-3.5 w-3.5 text-amber-600" />
                      清理无效号
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleResetPoolHealth(pool)}
                      className={btnGhostCls}
                    >
                      <RotateCcw className="h-3.5 w-3.5" /> 重置冷却
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setEditingPool({
                          id: pool.id,
                          name: pool.name,
                          description: pool.description,
                          account_ids: [...pool.account_ids],
                          strategy: pool.strategy,
                          cooldown_base_secs: pool.cooldown_base_secs,
                        })
                      }
                      className={btnGhostCls}
                    >
                      <Pencil className="h-3.5 w-3.5" /> 编辑
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setDeletingPool(pool);
                        setDeletePoolIncludeLocalSas(false);
                      }}
                      title="删除号池（可选同步删除本地 SA 或前往全链路云端清理）"
                      className={btnDangerCls}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                }
              >
                {selectableDrives.length > 0 && members.length > 0 && (
                  <div className="px-4 py-2.5 bg-slate-50/70 dark:bg-zinc-900/50 border-b border-slate-200/80 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[11px] font-medium text-slate-500 dark:text-zinc-400">
                        权限视图：
                      </span>
                      <select
                        value={activeRoleDriveId}
                        onChange={(e) =>
                          setSelectedRoleDriveByPool((prev) => ({
                            ...prev,
                            [pool.id]: e.target.value,
                          }))
                        }
                        className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200"
                      >
                        {selectableDrives.map((d) => (
                          <option key={d.drive_id} value={d.drive_id}>
                            {d.drive_name}
                          </option>
                        ))}
                      </select>
                      {roleMgr > 0 && (
                        <span className="rounded-full border border-purple-200 dark:border-purple-800/70 bg-purple-50 dark:bg-purple-950/50 px-2 py-0.5 text-[11px] font-medium text-purple-700 dark:text-purple-300">
                          管理员 {roleMgr}
                        </span>
                      )}
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                          roleCm > 0
                            ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-300'
                            : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-500 dark:text-zinc-400'
                        }`}
                      >
                        内容管理员 {roleCm}
                      </span>
                      {roleContrib > 0 && (
                        <span className="rounded-full border border-sky-200 dark:border-sky-800/70 bg-sky-50 dark:bg-sky-950/50 px-2 py-0.5 text-[11px] font-medium text-sky-700 dark:text-sky-300">
                          贡献者 {roleContrib}
                        </span>
                      )}
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                          roleViewer > 0
                            ? 'border-indigo-200 dark:border-indigo-800/70 bg-indigo-50 dark:bg-indigo-950/50 text-indigo-700 dark:text-indigo-300'
                            : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-500 dark:text-zinc-400'
                        }`}
                      >
                        查看者 {roleViewer}
                      </span>
                      {roleNoAccess > 0 && (
                        <span className="rounded-full border border-red-200 dark:border-red-800/70 bg-red-50 dark:bg-red-950/50 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300">
                          无权限 {roleNoAccess}
                        </span>
                      )}
                      {roleUnknown > 0 && (
                        <span className="rounded-full border border-slate-200 dark:border-zinc-700 bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          未检测 {roleUnknown}
                        </span>
                      )}
                    </div>
                    <div className="text-[11px]">
                      {writableUnlocked > 0 ? (
                        <span className="inline-flex items-center gap-1 text-emerald-700 dark:text-emerald-300 font-medium">
                          <Check className="h-3.5 w-3.5 shrink-0" />
                          <span>{writableUnlocked} 个可写账号就绪（支持拉树 / 拉元数据 / 云端去重与回传）</span>
                        </span>
                      ) : cloudWritableLocked > 0 ? (
                        <span className="inline-flex items-center gap-1 text-amber-700 dark:text-amber-300 font-medium">
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                          <span>有 {cloudWritableLocked} 个云端内容管理员，但均开启了本地只读锁（关闭只读锁即可写入/去重）</span>
                        </span>
                      ) : roleViewer > 0 && roleUnknown === 0 ? (
                        <span className="text-indigo-700 dark:text-indigo-300">
                          只读并发池（可并发拉树与拉元数据；如需云端去重请另配「内容管理员」SA）
                        </span>
                      ) : (
                        <span className="text-slate-500 dark:text-zinc-400">
                          点击右上角「检测网盘权限」识别各成员在「{activeRoleDrive?.drive_name || '目标盘'}」中的真实角色
                        </span>
                      )}
                    </div>
                  </div>
                )}

                {report && (
                  <div className="px-4 py-2.5 bg-slate-50/80 dark:bg-zinc-900/70 border-b border-slate-200/80 dark:border-zinc-800 space-y-1.5">
                    <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                      最近测活结果：正常 {report.ok_count} / {report.total}
                    </div>
                    <div className="flex flex-wrap gap-2">
                      {report.results.map((r) => (
                        <span
                          key={r.account_id}
                          title={r.message}
                          className={`inline-flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
                            r.ok
                              ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50/60 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
                              : 'border-red-200 dark:border-red-800/70 bg-red-50/60 dark:bg-red-950/30 text-red-700 dark:text-red-300'
                          }`}
                        >
                          {r.ok ? (
                            <CheckCircle2 className="h-3 w-3" />
                          ) : (
                            <XCircle className="h-3 w-3" />
                          )}
                          <span>{r.name}</span>
                          <span className="font-mono opacity-75">{r.latency_ms}ms</span>
                        </span>
                      ))}
                    </div>
                  </div>
                )}

                <div className="overflow-x-auto">
                  <table className="w-full border-collapse">
                    <thead>
                      <tr>
                        <th className={tableThCls}>成员账号</th>
                        <th className={tableThCls}>类型 / QPS</th>
                        <th className={tableThCls}>
                          网盘角色{activeRoleDrive ? `（${activeRoleDrive.drive_name}）` : ''}
                        </th>
                        <th className={tableThCls}>健康状态</th>
                        <th className={tableThCls}>在飞 / 累计请求</th>
                        <th className={tableThCls}>错误 / 平均延迟</th>
                      </tr>
                    </thead>
                    <tbody>
                      {members.length === 0 ? (
                        <tr>
                          <td colSpan={6} className="py-8 text-center text-xs text-slate-400">
                            该号池尚未勾选成员账号，请点击「编辑」添加
                          </td>
                        </tr>
                      ) : (
                        members.map((m) => {
                          const h = healthMap.get(m.id);
                          const isSa = m.auth_type === 'service_account';
                          const roleRec = activeRoleDriveId
                            ? roleMap.get(`${m.id}::${activeRoleDriveId}`)
                            : undefined;
                          return (
                            <tr
                              key={m.id}
                              className="hover:bg-slate-50 dark:hover:bg-zinc-800/50 transition-colors"
                            >
                              <td className={tableTdCls}>
                                <div className="font-medium text-slate-800 dark:text-zinc-200">
                                  {m.name}
                                </div>
                                <div className="text-[11px] font-mono text-slate-400">
                                  {m.email || '-'}
                                </div>
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <div className="flex items-center gap-1.5">
                                  <span
                                    className={`rounded px-1.5 py-0.5 text-[11px] font-medium ${
                                      isSa
                                        ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                        : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
                                    }`}
                                  >
                                    {isSa ? 'SA' : 'OAuth'}
                                  </span>
                                  <span className="font-mono text-xs text-slate-500">
                                    {m.qps_limit ? `${m.qps_limit} QPS` : '全局 QPS'}
                                  </span>
                                </div>
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <DriveRoleBadge
                                  role={roleRec}
                                  readOnlyLock={m.read_only_lock}
                                />
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <HealthBadge health={h} />
                              </td>
                              <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                                <span className="text-blue-600 dark:text-blue-400 font-semibold">
                                  {h?.inflight ?? 0}
                                </span>{' '}
                                / {h?.total_requests ?? 0}
                              </td>
                              <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                                <span
                                  className={
                                    (h?.total_errors ?? 0) > 0
                                      ? 'text-red-600 dark:text-red-400 font-medium'
                                      : 'text-slate-500'
                                  }
                                >
                                  {h?.total_errors ?? 0} 错
                                </span>{' '}
                                · {h?.avg_latency_ms ?? 0}ms
                              </td>
                            </tr>
                          );
                        })
                      )}
                    </tbody>
                  </table>
                </div>
              </Panel>
            );
          })}
        </div>
      )}

      {editingPool && (
        <Modal
          title={editingPool.id ? `编辑号池 - ${editingPool.name}` : '新建 Google 号池'}
          widthCls="max-w-2xl"
          onClose={() => !saving && setEditingPool(null)}
          footer={
            <>
              <button
                type="button"
                disabled={saving}
                onClick={() => setEditingPool(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={saving || !editingPool.name.trim()}
                onClick={() => void handleSavePool()}
                className={btnPrimaryCls}
              >
                {saving ? '保存中...' : '保存号池'}
              </button>
            </>
          }
        >
          <div className="space-y-2">
            <FormRow label="号池名称" required>
              <input
                value={editingPool.name}
                onChange={(e) => setEditingPool({ ...editingPool, name: e.target.value })}
                placeholder="例如：动漫只读并发池"
                className={inputCls}
              />
            </FormRow>
            <FormRow label="备注说明">
              <input
                value={editingPool.description}
                onChange={(e) => setEditingPool({ ...editingPool, description: e.target.value })}
                placeholder="选填，说明适用共享盘或项目来源"
                className={inputCls}
              />
            </FormRow>
            <FormRow
              label="API 调度策略"
              tip="最小并发+健康优先会自动避开繁忙和慢响应账号；轮询均匀分发；主备故障转移平时只用首个健康号，撞限流才切备用号"
            >
              <select
                value={editingPool.strategy}
                onChange={(e) =>
                  setEditingPool({
                    ...editingPool,
                    strategy: e.target.value as PoolScheduleStrategy,
                  })
                }
                className={selectCls}
              >
                <option value="least_inflight">最小并发 + 健康度优先（推荐）</option>
                <option value="round_robin">轮询分发（Round-Robin）</option>
                <option value="failover">主备故障转移（撞限流自动切备用）</option>
              </select>
            </FormRow>
            <FormRow
              label="429 冷却基准（秒）"
              tip="触发 429 限流后的首次冷却秒数，连续触发将指数退避拉长"
            >
              <input
                type="number"
                min={5}
                max={600}
                value={editingPool.cooldown_base_secs}
                onChange={(e) =>
                  setEditingPool({
                    ...editingPool,
                    cooldown_base_secs: Number(e.target.value) || 15,
                  })
                }
                className={inputCls}
              />
            </FormRow>
            <FormRow
              label={`成员账号 (${editingPool.account_ids.length})`}
              tip="请确保勾选的账号或 SA 组均已被加入目标共享盘的成员列表"
            >
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 max-h-56 overflow-y-auto divide-y divide-slate-100 dark:divide-zinc-800/80">
                {accounts.length === 0 ? (
                  <div className="py-6 text-center text-xs text-slate-400">
                    暂无可选账号，请先添加 OAuth 或批量导入 SA
                  </div>
                ) : (
                  accounts.map((a) => {
                    const checked = editingPool.account_ids.includes(a.id);
                    const isSa = a.auth_type === 'service_account';
                    return (
                      <label
                        key={a.id}
                        className="flex items-center justify-between gap-2 px-3 py-2 text-xs hover:bg-slate-50 dark:hover:bg-zinc-800/50 cursor-pointer"
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => toggleMember(a.id)}
                            className="rounded border-slate-300 text-blue-600"
                          />
                          <span className="font-medium text-slate-800 dark:text-zinc-200 truncate">
                            {a.name}
                          </span>
                          <span className="font-mono text-[11px] text-slate-400 truncate">
                            {a.email}
                          </span>
                        </span>
                        <span className="flex items-center gap-1.5 shrink-0">
                          <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px]">
                            {isSa ? 'SA' : 'OAuth'}
                          </span>
                          <span className="text-[10px] text-slate-400">
                            {a.read_only_lock ? '只读' : '读写'}
                          </span>
                        </span>
                      </label>
                    );
                  })
                )}
              </div>
            </FormRow>
          </div>
        </Modal>
      )}

      {/* 10-per-batch SA Email Copy Modal */}
      {copyEmailsModal && (
        <Modal
          title={`复制 SA 邮箱（每批 10 个） - ${copyEmailsModal.poolName}`}
          widthCls="max-w-3xl"
          onClose={() => setCopyEmailsModal(null)}
          footer={
            <button
              type="button"
              onClick={() => setCopyEmailsModal(null)}
              className={btnSecondaryCls}
            >
              关闭
            </button>
          }
        >
          <CopySaEmailsBox emails={copyEmailsModal.emails} notify={notify} />
        </Modal>
      )}

      {/* Pool Shared Drive Grant / Revoke Modal */}
      {authModalPool && (
        <Modal
          title={`号池授权与全链路清理 · ${authModalPool.name}`}
          widthCls="max-w-5xl"
          onClose={() => !authBusy && setAuthModalPool(null)}
          footer={
            <button
              type="button"
              disabled={authBusy}
              onClick={() => setAuthModalPool(null)}
              className={btnSecondaryCls}
            >
              关闭
            </button>
          }
        >
          <div className="space-y-4">
            <UnderlineTabs
              active={authModalTab}
              onChange={(k) => {
                setAuthModalTab(k);
                setCleanupReport(null);
              }}
              tabs={[
                { key: 'grant', label: '批量授权（3 模式）' },
                { key: 'cleanup', label: '全链路安全清理（授权 / 群组 / SA / 本地）' },
              ]}
            />

            {authModalTab === 'grant' ? (
              <div className="space-y-3">
                <FormRow label="授权模式">
                  <div className="flex flex-wrap gap-2">
                    {(
                      [
                        { key: 'org_group', label: '模式 1 · 域名组织群组 API' },
                        { key: 'free_group', label: '模式 2 · 免费群组 (@googlegroups)' },
                        { key: 'direct_sa', label: '模式 3 · 管理员直加 SA' },
                      ] as const
                    ).map((m) => (
                      <button
                        key={m.key}
                        type="button"
                        onClick={() => setAuthMode(m.key)}
                        className={`rounded-md border px-2.5 py-1 text-xs font-medium ${
                          authMode === m.key
                            ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                            : 'border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
                        }`}
                      >
                        {m.label}
                      </button>
                    ))}
                  </div>
                </FormRow>

                {authMode === 'org_group' && (
                  <>
                    <FormRow label="域名群组管理员" required>
                      <div className="flex gap-2">
                        <select
                          value={authOrgAccId}
                          onChange={(e) => {
                            setAuthOrgAccId(e.target.value);
                            setOrgGroups([]);
                          }}
                          className={selectCls}
                        >
                          <option value="">-- 请选择域名群组管理员 OAuth 账号（角色 C）--</option>
                          {oauthAccounts.map((a) => (
                            <option key={a.id} value={a.id}>
                              {a.name} ({a.email})
                            </option>
                          ))}
                        </select>
                        <button
                          type="button"
                          disabled={loadingOrgGroups || !authOrgAccId}
                          onClick={() => void handleLoadOrgGroups(authOrgAccId)}
                          className={`${btnSecondaryCls} shrink-0`}
                        >
                          {loadingOrgGroups ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <RefreshCw className="h-3.5 w-3.5" />
                          )}
                          读取已有群组
                        </button>
                      </div>
                    </FormRow>
                    <FormRow
                      label="组织群组邮箱"
                      required
                      tip="填写新建或已有域名群组邮箱（若不存在将自动创建）"
                    >
                      <div className="space-y-1.5">
                        <input
                          value={authGroupEmail}
                          onChange={(e) => setAuthGroupEmail(e.target.value)}
                          placeholder="sa-pool@your-domain.com"
                          className={`${inputCls} font-mono text-xs`}
                        />
                        {orgGroups.length > 0 && (
                          <div className="flex flex-wrap gap-1.5">
                            {orgGroups.map((g) => (
                              <button
                                key={g.email}
                                type="button"
                                onClick={() => setAuthGroupEmail(g.email)}
                                className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                                  authGroupEmail.trim().toLowerCase() === g.email.toLowerCase()
                                    ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                    : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-indigo-400'
                                }`}
                              >
                                {g.email}
                                {g.direct_members_count != null
                                  ? ` (${g.direct_members_count}人)`
                                  : ''}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    </FormRow>
                  </>
                )}

                {authMode === 'free_group' && (
                  <FormRow
                    label="免费群组邮箱 (选填)"
                    tip="可留空仅输出分批复制清单，或填入 @googlegroups.com 群组邮箱"
                  >
                    <input
                      value={authGroupEmail}
                      onChange={(e) => setAuthGroupEmail(e.target.value)}
                      placeholder="your-group@googlegroups.com"
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </FormRow>
                )}

                <FormRow
                  label={authMode === 'direct_sa' ? '共享盘管理员账号' : '共享盘管理员 (选填)'}
                  required={authMode === 'direct_sa'}
                  tip={
                    authMode === 'direct_sa'
                      ? '需要目标共享盘的管理员权限'
                      : '留空则不操作共享盘，由你手动将群组添加到目标共享盘'
                  }
                >
                  <select
                    value={authDriveAdminId}
                    onChange={(e) => setAuthDriveAdminId(e.target.value)}
                    className={selectCls}
                  >
                    <option value="">
                      {authMode === 'direct_sa'
                        ? '-- 请选择共享盘管理员 OAuth 账号 --'
                        : '不填写（手动将群组加入共享盘）'}
                    </option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </select>
                </FormRow>

                {(authMode === 'direct_sa' || authDriveAdminId) && (
                  <>
                    <FormRow label="授予角色">
                      <select
                        value={authDriveRole}
                        onChange={(e) => setAuthDriveRole(e.target.value as any)}
                        className={selectCls}
                      >
                        <option value="reader">查看者 (Viewer · 只读拉树与拉元数据)</option>
                        <option value="fileOrganizer">
                          内容管理员 (Content Manager · 可去重与回传)
                        </option>
                        <option value="contributor">贡献者 (Contributor · 仅可读/上传)</option>
                      </select>
                    </FormRow>
                    <FormRow label="目标共享盘">
                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                        {teamDrives.map((d) => {
                          const checked = authDriveIds.includes(d.drive_id);
                          return (
                            <label
                              key={d.drive_id}
                              className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                            >
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() =>
                                  setAuthDriveIds((prev) =>
                                    prev.includes(d.drive_id)
                                      ? prev.filter((x) => x !== d.drive_id)
                                      : [...prev, d.drive_id]
                                  )
                                }
                              />
                              <span className="truncate">{d.drive_name}</span>
                            </label>
                          );
                        })}
                      </div>
                    </FormRow>
                  </>
                )}

                <div className="flex justify-end pt-1">
                  <button
                    type="button"
                    disabled={authBusy}
                    onClick={() => void handleRunPoolGrant()}
                    className={btnPrimaryCls}
                  >
                    {authBusy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <KeyRound className="h-3.5 w-3.5" />
                    )}
                    执行授权
                  </button>
                </div>

                {authRunReport && (
                  <div className="space-y-3 rounded-lg border border-slate-200 dark:border-zinc-800 p-3 bg-slate-50/50 dark:bg-zinc-900/40 text-xs">
                    <div className="font-medium text-slate-800 dark:text-zinc-200">
                      执行结果：群组 +{authRunReport.group_members_added} · 网盘权限 +
                      {authRunReport.drive_perms_created} / 更新 {authRunReport.drive_perms_updated}{' '}
                      / 跳过 {authRunReport.drive_perms_skipped} · 错误 {authRunReport.errors.length}
                    </div>
                    {authRunReport.target_sa_emails.length > 0 && authMode === 'free_group' && (
                      <CopySaEmailsBox
                        emails={authRunReport.target_sa_emails}
                        groupEmail={authRunReport.group_email || undefined}
                        notify={notify}
                      />
                    )}
                    {authRunReport.steps.map((s, idx) => (
                      <div key={idx} className="flex items-start gap-1.5 text-[11px] text-slate-600 dark:text-zinc-400">
                        {s.ok ? (
                          <Check className="h-3.5 w-3.5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
                        ) : (
                          <X className="h-3.5 w-3.5 shrink-0 mt-0.5 text-red-600 dark:text-red-400" />
                        )}
                        <span>{s.message}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            ) : (
              <div className="space-y-3">
                <div className="text-xs text-slate-500 dark:text-zinc-400">
                  按共享盘、域名群组、GCP 云端 SA、本地记录顺序清理；需先执行 Dry-Run 预览核对清单，不删个人管理员或 GCP 项目。
                </div>

                <CleanupStageList
                  stages={[
                    {
                      id: 'stage-1',
                      title: '阶段 1 · 收回共享盘权限（直加 SA、域名群组与免费群组）',
                      badge: 'Drive API · 免人机',
                      checked: cleanRevokeDrive,
                      onToggle: (checked) => {
                        setCleanRevokeDrive(checked);
                        setCleanupReport(null);
                      },
                      children: cleanRevokeDrive ? (
                        <div className="space-y-2.5">
                          <FormRow label="共享盘管理员 (角色 B)" required>
                            <select
                              value={authDriveAdminId}
                              onChange={(e) => {
                                setAuthDriveAdminId(e.target.value);
                                setCleanupReport(null);
                              }}
                              className={selectCls}
                            >
                              <option value="">-- 请选择共享盘管理员 OAuth 账号 --</option>
                              {oauthAccounts.map((a) => (
                                <option key={a.id} value={a.id}>
                                  {a.name} ({a.email})
                                </option>
                              ))}
                            </select>
                          </FormRow>
                          <FormRow label="目标共享盘">
                            <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                              {teamDrives.map((d) => {
                                const checked = authDriveIds.includes(d.drive_id);
                                return (
                                  <label
                                    key={d.drive_id}
                                    className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                                  >
                                    <input
                                      type="checkbox"
                                      checked={checked}
                                      onChange={() => {
                                        setCleanupReport(null);
                                        setAuthDriveIds((prev) =>
                                          prev.includes(d.drive_id)
                                            ? prev.filter((x) => x !== d.drive_id)
                                            : [...prev, d.drive_id]
                                        );
                                      }}
                                    />
                                    <span className="truncate">{d.drive_name}</span>
                                  </label>
                                );
                              })}
                            </div>
                          </FormRow>
                        </div>
                      ) : undefined,
                    },
                    {
                      id: 'stage-2',
                      title: '阶段 2 · 群组清理（可选填关联群组邮箱）',
                      children: (
                        <div className="space-y-2.5">
                          <FormRow
                            label="域名群组管理员 (角色 C)"
                            tip="读取域名群组列表或清理域名群组时必填；免费群组可不选"
                          >
                            <div className="flex gap-2">
                              <select
                                value={authOrgAccId}
                                onChange={(e) => {
                                  setAuthOrgAccId(e.target.value);
                                  setOrgGroups([]);
                                  setCleanupReport(null);
                                }}
                                className={selectCls}
                              >
                                <option value="">-- 可选：域名群组管理员账号（角色 C）--</option>
                                {oauthAccounts.map((a) => (
                                  <option key={a.id} value={a.id}>
                                    {a.name} ({a.email})
                                  </option>
                                ))}
                              </select>
                              <button
                                type="button"
                                disabled={loadingOrgGroups || !authOrgAccId}
                                onClick={() => void handleLoadOrgGroups(authOrgAccId)}
                                className={`${btnSecondaryCls} shrink-0`}
                              >
                                {loadingOrgGroups ? (
                                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                  <RefreshCw className="h-3.5 w-3.5" />
                                )}
                                读取群组
                              </button>
                            </div>
                          </FormRow>

                          <FormRow
                            label="群组邮箱 (选填)"
                            tip="阶段 1 会一并从共享盘踢出该群组；若是自有域名群组，下方可勾选移出成员或删除群组"
                          >
                            <div className="space-y-1.5">
                              <input
                                value={authGroupEmail}
                                onChange={(e) => {
                                  setAuthGroupEmail(e.target.value);
                                  setCleanupReport(null);
                                }}
                                placeholder="sa-pool@your-domain.com 或 xxx@googlegroups.com"
                                className={`${inputCls} font-mono text-xs`}
                              />
                              {orgGroups.length > 0 && (
                                <div className="flex flex-wrap gap-1.5">
                                  {orgGroups.map((g) => (
                                    <button
                                      key={g.email}
                                      type="button"
                                      onClick={() => {
                                        setAuthGroupEmail(g.email);
                                        setCleanupReport(null);
                                      }}
                                      className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                                        authGroupEmail.trim().toLowerCase() === g.email.toLowerCase()
                                          ? 'border-blue-500 bg-slate-100 text-blue-700 dark:bg-zinc-800 dark:text-blue-300'
                                          : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-slate-300'
                                      }`}
                                    >
                                      {g.email}
                                      {g.direct_members_count != null
                                        ? ` (${g.direct_members_count}人)`
                                        : ''}
                                    </button>
                                  ))}
                                </div>
                              )}
                            </div>
                          </FormRow>

                          {isFreeGroupEmailInput ? (
                            <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-2">
                              <span>
                                免费 <code>@googlegroups.com</code> 群组可通过阶段 1 从共享盘移出；如需删除群成员请前往网页端。
                              </span>
                              <a
                                href={freeGroupManageUrl}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-1 rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
                              >
                                打开免费群成员页 <ExternalLink className="h-3.5 w-3.5" />
                              </a>
                            </div>
                          ) : (
                            <div className="flex flex-wrap gap-4 pt-1 text-xs">
                              <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                                <input
                                  type="checkbox"
                                  checked={cleanRemoveOrgMembers}
                                  onChange={(e) => {
                                    setCleanRemoveOrgMembers(e.target.checked);
                                    setCleanupReport(null);
                                  }}
                                />
                                从该域名群组移出本号池 SA 成员（保留群组本身与人类群主）
                              </label>
                              <label className="inline-flex items-center gap-2 cursor-pointer text-red-700 dark:text-red-400">
                                <input
                                  type="checkbox"
                                  checked={cleanDeleteOrgGroup}
                                  onChange={(e) => {
                                    setCleanDeleteOrgGroup(e.target.checked);
                                    setCleanupReport(null);
                                  }}
                                />
                                同时永久删除该域名群组本身
                              </label>
                            </div>
                          )}
                        </div>
                      ),
                    },
                    {
                      id: 'stage-3',
                      title: '阶段 3 · 删除 GCP 云端 Service Account（保留 GCP 项目本身）',
                      badge: 'IAM API · 仅删用户自建 SA',
                      checked: cleanDeleteGcpSas,
                      onToggle: (checked) => {
                        setCleanDeleteGcpSas(checked);
                        setCleanupReport(null);
                      },
                      children: cleanDeleteGcpSas ? (
                        <div className="space-y-2">
                          <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                            云端 SA 删除后本地私钥立即失效，建议同时勾选阶段 4 清理本地记录。
                          </div>
                          <FormRow label="GCP 建号账号 (角色 A)" required>
                            <select
                              value={authGcpAccId}
                              onChange={(e) => {
                                setAuthGcpAccId(e.target.value);
                                setCleanupReport(null);
                              }}
                              className={selectCls}
                            >
                              <option value="">-- 请选择带 cloud-platform 权限的账号 --</option>
                              {oauthAccounts.map((a) => (
                                <option key={a.id} value={a.id}>
                                  {a.name} ({a.email})
                                </option>
                              ))}
                            </select>
                          </FormRow>
                        </div>
                      ) : undefined,
                    },
                    {
                      id: 'stage-4',
                      title: '阶段 4 · StrmFlow 本地记录清理（可选）',
                      children: (
                        <div className="flex flex-wrap gap-4 text-xs">
                          <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                            <input
                              type="checkbox"
                              checked={cleanDeleteLocalSas}
                              onChange={(e) => {
                                setCleanDeleteLocalSas(e.target.checked);
                                setCleanupReport(null);
                              }}
                            />
                            删除 StrmFlow 本地 SA 记录（自动跳过被其他号池或网盘主账号引用的 SA）
                          </label>
                          <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                            <input
                              type="checkbox"
                              checked={cleanDeletePool}
                              onChange={(e) => {
                                setCleanDeletePool(e.target.checked);
                                setCleanupReport(null);
                              }}
                            />
                            同步删除本号池分组（关联网盘自动解绑，不影响网盘本身）
                          </label>
                        </div>
                      ),
                    },
                  ]}
                />

                <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                  <button
                    type="button"
                    disabled={authBusy}
                    onClick={() => void handleRunPoolCleanup(true)}
                    className={btnSecondaryCls}
                  >
                    {cleanupRunMode === 'preview' ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : null}
                    {cleanupRunMode === 'preview'
                      ? `正在 Dry-Run 预览 (${cleanupElapsedSec}s)...`
                      : '步骤 1 · Dry-Run 预览全部待清理项'}
                  </button>
                  {cleanupReport && !cleanupReport.dry_run && cleanupReport.errors.length === 0 ? (
                    <span className="inline-flex items-center gap-1.5 h-7 rounded-md border border-emerald-300 dark:border-emerald-700 bg-emerald-50 dark:bg-emerald-950/50 px-3 text-xs font-semibold text-emerald-700 dark:text-emerald-300">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      本次清理已执行完毕 ({cleanupReport.total_executed}/{cleanupReport.total_matched})
                    </span>
                  ) : (
                    <button
                      type="button"
                      disabled={
                        authBusy ||
                        !cleanupReport ||
                        !cleanupReport.dry_run ||
                        cleanupReport.total_matched === 0
                      }
                      onClick={() => {
                        if (!cleanupReport) return;
                        const parts: string[] = [];
                        if (cleanupReport.drive_matched > 0)
                          parts.push(`收回共享盘权限 ${cleanupReport.drive_matched} 条`);
                        if (cleanupReport.org_group_members_matched > 0)
                          parts.push(`域名群组移出 SA ${cleanupReport.org_group_members_matched} 个`);
                        if (cleanupReport.org_group_will_delete)
                          parts.push(`永久删除域名群组 ${cleanupReport.org_group_email}`);
                        if (cleanupReport.gcp_sas_matched > 0)
                          parts.push(`删除 GCP 云端 SA ${cleanupReport.gcp_sas_matched} 个`);
                        if (cleanupReport.local_sas_matched > 0)
                          parts.push(`删除本地 SA 记录 ${cleanupReport.local_sas_matched} 个`);
                        if (cleanupReport.pool_will_delete)
                          parts.push(`删除号池「${authModalPool.name}」`);
                        if (
                          !confirm(
                            `确认执行以下清理操作？\n\n• ${parts.join('\n• ')}\n\n已核对 Dry-Run 清单后点击确定继续。`
                          )
                        ) {
                          return;
                        }
                        void handleRunPoolCleanup(false);
                      }}
                      className={btnDangerCls}
                    >
                      {cleanupRunMode === 'execute' ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldOff className="h-3.5 w-3.5" />
                      )}
                      {cleanupRunMode === 'execute'
                        ? `正在执行云端清理 (${cleanupElapsedSec}s)...`
                        : `步骤 2 · 确认执行清理 (${cleanupReport?.dry_run ? cleanupReport.total_matched : 0})`}
                    </button>
                  )}
                </div>

                {authBusy && cleanupRunMode && (
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2">
                    <div className="flex items-center justify-between gap-3">
                      <div className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
                        <Loader2 className="h-4 w-4 animate-spin shrink-0 text-blue-600 dark:text-blue-400" />
                        <span>
                          {cleanupRunMode === 'execute'
                            ? '正在执行全链路云端与本地清理，请勿关闭窗口…'
                            : '正在扫描云端与本地待清理清单（只读 Dry-Run）…'}
                        </span>
                      </div>
                      <span className="font-mono text-xs font-semibold text-slate-600 dark:text-zinc-300 whitespace-nowrap">
                        已耗时 {cleanupElapsedSec}s
                      </span>
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      {cleanupLiveJob?.phase
                        ? `当前进度：${cleanupLiveJob.phase}`
                        : cleanupRunMode === 'execute'
                          ? '正在按顺序调用 Google Drive / 域名群组 / GCP IAM 接口逐项清理（通常耗时 20–60 秒）…'
                          : '正在查询共享盘权限、域名群组成员与 GCP 云端 SA 状态…'}
                    </div>
                    {cleanupLiveJob && typeof cleanupLiveJob.total === 'number' && cleanupLiveJob.total > 0 ? (
                      <div className="space-y-1">
                        <div className="h-2 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
                          <div
                            className="h-full rounded-full bg-blue-600 dark:bg-blue-400 transition-all duration-300"
                            style={{
                              width: `${Math.min(100, Math.round((cleanupLiveJob.processed / cleanupLiveJob.total) * 100))}%`,
                            }}
                          />
                        </div>
                        <div className="flex justify-between font-mono text-[10px] text-slate-500 dark:text-zinc-400">
                          <span>已完成 {cleanupLiveJob.processed} / {cleanupLiveJob.total}</span>
                          <span>{Math.min(100, Math.round((cleanupLiveJob.processed / cleanupLiveJob.total) * 100))}%</span>
                        </div>
                      </div>
                    ) : (
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
                        <div className="h-full w-1/3 rounded-full bg-blue-500 animate-pulse" />
                      </div>
                    )}
                  </div>
                )}

                {cleanupReport && (() => {
                  const isDone = !cleanupReport.dry_run;
                  const allCleanOk = isDone && cleanupReport.errors.length === 0;
                  const cleanupThCls =
                    'sticky top-0 z-10 px-3 py-2 text-left text-[11px] font-semibold text-slate-600 dark:text-zinc-300 bg-slate-100 dark:bg-zinc-900 border-b border-slate-200 dark:border-zinc-800 whitespace-nowrap';
                  const cleanupTdCls =
                    'px-3 py-2 text-xs text-slate-800 dark:text-zinc-200 border-b border-slate-100 dark:border-zinc-800/70 align-middle';
                  const summaryBadgeCls = allCleanOk
                    ? 'rounded-full border border-emerald-200 dark:border-emerald-800/80 bg-emerald-100/90 dark:bg-emerald-950/60 px-2.5 py-0.5 font-medium text-emerald-800 dark:text-emerald-200'
                    : 'rounded-full border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 px-2.5 py-0.5 font-medium text-slate-700 dark:text-zinc-200';
                  const okPillCls =
                    'inline-flex items-center gap-1 whitespace-nowrap rounded-full bg-emerald-100 dark:bg-emerald-950/70 border border-emerald-200 dark:border-emerald-800 px-2 py-0.5 text-[11px] font-semibold text-emerald-700 dark:text-emerald-300';
                  const waitPillCls =
                    'inline-flex items-center whitespace-nowrap rounded-full bg-amber-50 dark:bg-amber-950/50 border border-amber-200 dark:border-amber-800/70 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300';
                  const errPillCls =
                    'inline-flex items-center whitespace-nowrap rounded-full bg-red-100 dark:bg-red-950/70 border border-red-200 dark:border-red-800 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300';

                  return (
                    <div
                      ref={cleanupResultRef}
                      className={`rounded-lg border overflow-hidden space-y-3 p-3.5 text-xs ${
                        allCleanOk
                          ? 'border-emerald-300 dark:border-emerald-700/80 bg-emerald-50/70 dark:bg-emerald-950/20'
                          : isDone
                            ? 'border-amber-300 dark:border-amber-700/80 bg-amber-50/60 dark:bg-amber-950/20'
                            : 'border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/40'
                      }`}
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex items-center gap-2 font-semibold text-sm">
                          {allCleanOk ? (
                            <CheckCircle2 className="h-5 w-5 text-emerald-600 dark:text-emerald-400 shrink-0" />
                          ) : null}
                          <span
                            className={
                              allCleanOk
                                ? 'text-emerald-800 dark:text-emerald-200'
                                : 'text-slate-800 dark:text-zinc-100'
                            }
                          >
                            {cleanupReport.dry_run
                              ? `预览结果：共匹配 ${cleanupReport.total_matched} 项待清理（尚未改动任何云端或本地数据）`
                              : `全链路清理完成！共执行 ${cleanupReport.total_executed} / ${cleanupReport.total_matched} 项 · 耗时 ${(cleanupReport.duration_ms / 1000).toFixed(1)}s`}
                          </span>
                        </div>
                      </div>

                      <div className="flex flex-wrap gap-2 text-[11px]">
                        <span className={summaryBadgeCls}>
                          共享盘收回 {cleanupReport.dry_run ? cleanupReport.drive_matched : `${cleanupReport.drive_revoked}/${cleanupReport.drive_matched}`}
                        </span>
                        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
                          <span>
                            群组移出 {cleanupReport.dry_run ? cleanupReport.org_group_members_matched : `${cleanupReport.org_group_members_removed}/${cleanupReport.org_group_members_matched}`}
                          </span>
                          {cleanupReport.org_group_will_delete &&
                            (cleanupReport.dry_run ? (
                              <span>+ 删群</span>
                            ) : cleanupReport.org_group_deleted ? (
                              <span className="inline-flex items-center gap-0.5">
                                + 已删群 <Check className="h-3.5 w-3.5 shrink-0" />
                              </span>
                            ) : (
                              <span>+ 删群失败</span>
                            ))}
                        </span>
                        <span className={summaryBadgeCls}>
                          GCP SA {cleanupReport.dry_run ? cleanupReport.gcp_sas_matched : `${cleanupReport.gcp_sas_deleted}/${cleanupReport.gcp_sas_matched}`}
                        </span>
                        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
                          <span>
                            本地 SA {cleanupReport.dry_run ? cleanupReport.local_sas_matched : `${cleanupReport.local_sas_deleted}/${cleanupReport.local_sas_matched}`}
                          </span>
                          {cleanupReport.pool_will_delete &&
                            (cleanupReport.dry_run ? (
                              <span>+ 删池</span>
                            ) : cleanupReport.pool_deleted ? (
                              <span className="inline-flex items-center gap-0.5">
                                + 已删池 <Check className="h-3.5 w-3.5 shrink-0" />
                              </span>
                            ) : null)}
                        </span>
                      </div>

                      {isDone && cleanupReport.gcp_sas_deleted > 0 && cleanupReport.local_sas_deleted === 0 && !cleanupReport.pool_deleted && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400 leading-relaxed">
                          云端 SA 已删除，本地记录尚未清理；可勾选上方阶段 4 继续清理，或在号池删除弹窗中同步清理本地 SA。
                        </div>
                      )}

                      {cleanupReport.unbound_drives.length > 0 && (
                        <div className="text-[11px] text-amber-700 dark:text-amber-300">
                          删池后将自动解绑网盘（仅清除号池绑定，不影响网盘本身）：
                          {cleanupReport.unbound_drives.join('、')}
                        </div>
                      )}

                      {cleanupReport.drive_items.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>共享盘</th>
                                <th className={cleanupThCls}>类型</th>
                                <th className={cleanupThCls}>匹配邮箱</th>
                                <th className={cleanupThCls}>角色 / 状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.drive_items.map((it, i) => (
                                <tr key={`${it.drive_id}-${it.permission_id}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} whitespace-nowrap font-medium`}>{it.drive_name}</td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap text-slate-500`}>{it.perm_type}</td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>{it.email}</td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>
                                    {it.revoked ? (
                                      <span className={okPillCls}>
                                        <Check className="h-3.5 w-3.5 shrink-0" />
                                        <span>{it.role} · 已收回</span>
                                      </span>
                                    ) : it.error ? (
                                      <span className={errPillCls}>{it.error}</span>
                                    ) : (
                                      <span className={waitPillCls}>{it.role} · 待收回</span>
                                    )}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      )}

                      {cleanupReport.org_group_members.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>域名群组</th>
                                <th className={cleanupThCls}>待移出 SA</th>
                                <th className={cleanupThCls}>状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.org_group_members.map((m, i) => (
                                <tr key={`${m.member_email}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} font-mono text-[11px] whitespace-nowrap`}>
                                    {m.group_email}
                                  </td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                                    {m.member_email}
                                  </td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>
                                    {m.removed ? (
                                      <span className={okPillCls}>
                                        <Check className="h-3.5 w-3.5 shrink-0" />
                                        <span>已移出</span>
                                      </span>
                                    ) : m.error ? (
                                      <span className={errPillCls}>{m.error}</span>
                                    ) : (
                                      <span className={waitPillCls}>待移出</span>
                                    )}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      )}

                      {cleanupReport.gcp_sas.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>GCP 项目</th>
                                <th className={cleanupThCls}>云端 SA 邮箱</th>
                                <th className={cleanupThCls}>云端状态</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.gcp_sas.map((g, i) => (
                                <tr key={`${g.project_id}-${g.sa_email}-${i}`} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} font-mono text-[11px] whitespace-nowrap`}>
                                    {g.project_id}
                                  </td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                                    {g.sa_email}
                                  </td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>
                                    {g.deleted ? (
                                      <span className={okPillCls}>
                                        <Check className="h-3.5 w-3.5 shrink-0" />
                                        <span>已删除</span>
                                      </span>
                                    ) : !g.exists_in_gcp ? (
                                      <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-500">
                                        云端已不存在
                                      </span>
                                    ) : g.error ? (
                                      <span className={errPillCls}>{g.error}</span>
                                    ) : (
                                      <span className={waitPillCls}>云端存在 · 待删除</span>
                                    )}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      )}

                      {cleanupReport.local_sas.length > 0 && (
                        <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-950 max-h-56 overflow-auto">
                          <table className="w-full border-collapse text-xs">
                            <thead>
                              <tr>
                                <th className={cleanupThCls}>本地 SA</th>
                                <th className={cleanupThCls}>邮箱</th>
                                <th className={cleanupThCls}>处理</th>
                              </tr>
                            </thead>
                            <tbody>
                              {cleanupReport.local_sas.map((ls) => (
                                <tr key={ls.account_id} className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60">
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>{ls.name}</td>
                                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>
                                    {ls.email}
                                  </td>
                                  <td className={`${cleanupTdCls} whitespace-nowrap`}>
                                    {ls.deleted ? (
                                      <span className={okPillCls}>
                                        <Check className="h-3.5 w-3.5 shrink-0" />
                                        <span>已删除</span>
                                      </span>
                                    ) : ls.will_delete ? (
                                      <span className={waitPillCls}>待删除</span>
                                    ) : ls.used_as_drive_primary ? (
                                      <span className="inline-flex items-center whitespace-nowrap rounded-full bg-blue-50 dark:bg-blue-950/60 px-2 py-0.5 text-[11px] text-blue-700 dark:text-blue-300">
                                        保护跳过（网盘主号/Push号）
                                      </span>
                                    ) : (
                                      <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-600 dark:text-zinc-300">
                                        保护跳过（其他号池仍引用）
                                      </span>
                                    )}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      )}

                      <CleanupStepRows steps={cleanupReport.steps} errors={cleanupReport.errors} />
                    </div>
                  );
                })()}
              </div>
            )}
          </div>
        </Modal>
      )}

      {deletingPool && (
        <Modal
          title={`删除号池 · ${deletingPool.name}`}
          widthCls="max-w-lg"
          onClose={() => !deletingPoolBusy && setDeletingPool(null)}
          footer={
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={deletingPoolBusy}
                onClick={() => setDeletingPool(null)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                disabled={deletingPoolBusy}
                onClick={() => void handleConfirmDeletePool()}
                className={btnDangerCls}
              >
                {deletingPoolBusy ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Trash2 className="h-3.5 w-3.5" />
                )}
                确认删除号池
              </button>
            </div>
          }
        >
          <div className="space-y-3 text-xs">
            <p className="text-slate-600 dark:text-zinc-300">
              删除号池后，已绑定此号池的共享盘会自动回落到网盘主账号，不会影响任何云端文件。请选择对池内本地账号的处理方式：
            </p>
            <div className="space-y-2">
              <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5 cursor-pointer">
                <input
                  type="radio"
                  name="deletePoolScope"
                  checked={!deletePoolIncludeLocalSas}
                  onChange={() => setDeletePoolIncludeLocalSas(false)}
                  className="mt-0.5"
                />
                <div>
                  <div className="font-medium text-slate-800 dark:text-zinc-100">
                    仅删除号池分组（保留池内账号记录）
                  </div>
                  <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                    账号仍保留在「Google 账号」列表里，后续可编入其他号池。
                  </div>
                </div>
              </label>
              <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2.5 cursor-pointer">
                <input
                  type="radio"
                  name="deletePoolScope"
                  checked={deletePoolIncludeLocalSas}
                  onChange={() => setDeletePoolIncludeLocalSas(true)}
                  className="mt-0.5"
                />
                <div>
                  <div className="font-medium text-slate-800 dark:text-zinc-100">
                    删除号池 + 同步删除池内本地 SA 记录（仅删本地，不动云端）
                  </div>
                  <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                    仅删除本池独享的 Service Account 本地记录（绝不删个人 OAuth 账号或被其他号池/网盘引用的账号）。
                  </div>
                </div>
              </label>
            </div>
            <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 flex flex-wrap items-center justify-between gap-2">
              <span className="text-[11px] text-slate-600 dark:text-zinc-400">
                需要连同共享盘权限、域名群组或 GCP 云端 SA 一起彻底清理？
              </span>
              <button
                type="button"
                onClick={() => {
                  const target = deletingPool;
                  setDeletingPool(null);
                  handleOpenAuthModal(target, 'cleanup');
                }}
                className="inline-flex items-center gap-1 rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
              >
                <span>打开全链路清理</span>
                <ArrowRight className="h-3.5 w-3.5 shrink-0" />
              </button>
            </div>
          </div>
        </Modal>
      )}

      {/* 号池无效账号巡检与清理弹窗 */}
      {auditingPool && (
        <InvalidAccountAuditModal
          poolId={auditingPool.id}
          poolName={auditingPool.name}
          onClose={() => setAuditingPool(null)}
          onCleaned={onRefreshAll}
          notify={notify}
        />
      )}
    </div>
  );
}

// ============================================================================
// 2. Service Account (SA) JSON Batch Importer Tab
// ============================================================================

export function ServiceAccountImportTab({
  pools,
  onImported,
  notify,
}: {
  pools: AccountPool[];
  onImported: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [saText, setSaText] = useState('');
  const [loadedFileCount, setLoadedFileCount] = useState(0);
  const [namePrefix, setNamePrefix] = useState('');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [qpsLimit, setQpsLimit] = useState('');
  const [poolMode, setPoolMode] = useState<'none' | 'existing' | 'new'>('new');
  const [targetPoolId, setTargetPoolId] = useState(pools[0]?.id || '');
  const [newPoolName, setNewPoolName] = useState('SA 并发只读池');
  const [busy, setBusy] = useState(false);

  const handleFilesSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(e.target.files || []);
    if (files.length === 0) return;
    try {
      const parsedObjs: unknown[] = [];
      for (const f of files) {
        const text = await f.text();
        const obj = JSON.parse(text);
        if (Array.isArray(obj)) parsedObjs.push(...obj);
        else parsedObjs.push(obj);
      }
      setSaText(JSON.stringify(parsedObjs, null, 2));
      setLoadedFileCount(files.length);
      notify('info', `已读取 ${files.length} 个 SA JSON 文件，共 ${parsedObjs.length} 条记录`);
    } catch (err: any) {
      notify('error', `解析 JSON 文件失败：${err.message || err}`);
    } finally {
      e.target.value = '';
    }
  };

  const handleImport = async () => {
    if (!saText.trim()) {
      notify('error', '请先选择 SA JSON 文件或粘贴 JSON 内容');
      return;
    }
    setBusy(true);
    try {
      const qpsNum = qpsLimit.trim() ? Number(qpsLimit.trim()) : null;
      const res = await api.importServiceAccounts({
        sa_json_text: saText,
        name_prefix: namePrefix.trim(),
        read_only_lock: readOnlyLock,
        qps_limit: qpsNum && qpsNum > 0 ? qpsNum : null,
        pool_id: poolMode === 'existing' ? targetPoolId : '',
        new_pool_name: poolMode === 'new' ? newPoolName.trim() : '',
      });
      notify(
        'success',
        `导入完成：新增 ${res.created} 个，更新 ${res.updated} 个 Service Account`
      );
      setSaText('');
      setLoadedFileCount(0);
      await onImported();
    } catch (e: any) {
      notify('error', e.message || 'SA 批量导入失败');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel
      title="批量导入 Google Service Account (SA) JSON"
      right={
        <span className="inline-flex items-center gap-1 text-xs text-emerald-600 dark:text-emerald-400">
          <ShieldCheck className="h-3.5 w-3.5" /> 私钥落库后自动脱敏，接口不回显
        </span>
      }
    >
      <div className="space-y-2">
        <FormRow
          label="选择 JSON 文件"
          tip="可按住 Ctrl/Shift 一次多选整个 SA 目录下的所有 .json 文件，前端在本地合并后一次性提交"
        >
          <div className="flex flex-wrap items-center gap-2.5">
            <label className={`${btnSecondaryCls} cursor-pointer`}>
              <FolderUp className="h-3.5 w-3.5" />
              批量选择 .json 文件
              <input
                type="file"
                multiple
                accept=".json,application/json"
                onChange={(e) => void handleFilesSelected(e)}
                className="hidden"
              />
            </label>
            {loadedFileCount > 0 && (
              <span className="text-xs text-blue-600 dark:text-blue-400 font-medium">
                已载入 {loadedFileCount} 个文件
              </span>
            )}
          </div>
        </FormRow>

        <FormRow
          label="SA JSON 内容"
          required
          tip="支持单个对象、JSON 数组或多段拼接，导入前自动校验私钥格式"
        >
          <textarea
            rows={7}
            value={saText}
            onChange={(e) => setSaText(e.target.value)}
            placeholder={`{\n  "type": "service_account",\n  "project_id": "my-gcp-project",\n  "client_email": "sa-01@my-gcp-project.iam.gserviceaccount.com",\n  "private_key": "-----BEGIN PRIVATE KEY-----\\n...\\n-----END PRIVATE KEY-----\\n"\n}`}
            className={`${textareaCls} font-mono text-xs`}
          />
        </FormRow>

        <FormRow label="账号备注前缀">
          <input
            value={namePrefix}
            onChange={(e) => setNamePrefix(e.target.value)}
            placeholder="留空自动使用邮箱前缀 + Project ID"
            className={inputCls}
          />
        </FormRow>

        <FormRow
          label="单号 QPS 上限"
          tip="每个账号拥有独立令牌桶；留空则继承「系统设置」中的全局 Google QPS"
        >
          <input
            type="number"
            step="0.5"
            min="0.5"
            max="50"
            value={qpsLimit}
            onChange={(e) => setQpsLimit(e.target.value)}
            placeholder="留空继承全局默认（建议 4~8）"
            className={inputCls}
          />
        </FormRow>

        <FormRow label="只读保护锁">
          <div className="pt-1">
            <Switch
              checked={readOnlyLock}
              onChange={setReadOnlyLock}
              label={readOnlyLock ? '开启只读锁（签发 drive.readonly 令牌）' : '允许读写（签发 drive 令牌）'}
            />
          </div>
        </FormRow>

        <FormRow label="自动加入号池">
          <div className="space-y-2">
            <div className="flex flex-wrap gap-4 text-xs text-slate-700 dark:text-zinc-300 pt-1">
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'new'}
                  onChange={() => setPoolMode('new')}
                />
                自动创建新号池
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'existing'}
                  disabled={pools.length === 0}
                  onChange={() => {
                    setPoolMode('existing');
                    if (!targetPoolId && pools[0]) setTargetPoolId(pools[0].id);
                  }}
                />
                追加到已有号池
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  name="saPoolMode"
                  checked={poolMode === 'none'}
                  onChange={() => setPoolMode('none')}
                />
                仅导入账号
              </label>
            </div>
            {poolMode === 'new' && (
              <input
                value={newPoolName}
                onChange={(e) => setNewPoolName(e.target.value)}
                placeholder="新号池名称"
                className={inputCls}
              />
            )}
            {poolMode === 'existing' && pools.length > 0 && (
              <select
                value={targetPoolId}
                onChange={(e) => setTargetPoolId(e.target.value)}
                className={selectCls}
              >
                {pools.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}（现有 {p.account_ids.length} 号）
                  </option>
                ))}
              </select>
            )}
          </div>
        </FormRow>

        <div className="flex justify-end pt-3">
          <button
            type="button"
            disabled={busy || !saText.trim()}
            onClick={() => void handleImport()}
            className={btnPrimaryCls}
          >
            {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <FolderUp className="h-3.5 w-3.5" />}
            校验私钥并批量导入
          </button>
        </div>
      </div>
    </Panel>
  );
}
