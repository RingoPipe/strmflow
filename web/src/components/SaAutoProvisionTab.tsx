import { useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  Layers,
  Loader2,
  Play,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Users,
  XCircle,
} from 'lucide-react';
import type {
  AccountPool,
  DriveAdminCheckItem,
  DriveRecord,
  GcpProjectBrief,
  GoogleAccount,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../types';
import { api } from '../api';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Panel,
  Switch,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from './UiPrimitives';

export const GCP_REQUIRED_APIS: {
  id: string;
  label: string;
  desc: string;
  optionalForOrg?: boolean;
}[] = [
  {
    id: 'cloudresourcemanager.googleapis.com',
    label: 'Cloud Resource Manager API',
    desc: '列举 / 新建 GCP 项目',
  },
  {
    id: 'iam.googleapis.com',
    label: 'IAM API',
    desc: '批量创建 / 删除 SA 及下载私钥',
  },
  {
    id: 'serviceusage.googleapis.com',
    label: 'Service Usage API',
    desc: '自动为新建子项目启用 Drive API',
  },
  {
    id: 'drive.googleapis.com',
    label: 'Google Drive API',
    desc: '共享盘授权与权限检测',
  },
  {
    id: 'cloudidentity.googleapis.com',
    label: 'Cloud Identity API',
    desc: '可选 · 域名组织群组自动拉人/清理',
    optionalForOrg: true,
  },
];

export function extractGcpProjectFromClientOrError(errorText = '', clientId = ''): string {
  const errMatch = errorText.match(/[?&]project=([a-zA-Z0-9_-]+)/);
  if (errMatch?.[1]) return errMatch[1];
  const cidMatch = clientId.trim().match(/^(\d+)-[a-zA-Z0-9_]+\.apps\.googleusercontent\.com/i);
  if (cidMatch?.[1]) return cidMatch[1];
  return '';
}

export function extractDisabledApiFromError(errorText = ''): string {
  const m = errorText.match(/\/apis\/api\/([a-z0-9.-]+)\//i);
  return m?.[1]?.toLowerCase() || '';
}

export function isGcpApiDisabledError(errorText = ''): boolean {
  const s = errorText.toLowerCase();
  return (
    s.includes('service_disabled') ||
    s.includes('尚未启用该 google cloud api') ||
    s.includes('console.developers.google.com/apis/api/') ||
    s.includes('has not been used in project')
  );
}

/**
 * Reusable quick-jump panel showing clickable Google Cloud Console enable links for
 * the OAuth Client's host GCP project (extracted from error URL or Client ID prefix).
 */
export function GcpApiEnableCard({
  mode,
  errorText = '',
  clientId = '',
  highlightOrgGroup = false,
  onRetry,
  retrying = false,
  onDismiss,
}: {
  mode: 'error' | 'proactive';
  errorText?: string;
  clientId?: string;
  highlightOrgGroup?: boolean;
  onRetry?: () => void;
  retrying?: boolean;
  onDismiss?: () => void;
}) {
  const projectNum = extractGcpProjectFromClientOrError(errorText, clientId);
  const failedApi = extractDisabledApiFromError(errorText);
  const buildUrl = (apiId: string) =>
    projectNum
      ? `https://console.developers.google.com/apis/api/${apiId}/overview?project=${encodeURIComponent(projectNum)}`
      : `https://console.developers.google.com/apis/library/${apiId}`;

  return (
    <div
      className={`rounded-lg border px-3.5 py-3 text-xs space-y-2.5 ${
        mode === 'error'
          ? 'border-amber-300 dark:border-amber-700/80 bg-amber-50/85 dark:bg-amber-950/35 text-amber-900 dark:text-amber-100'
          : 'border-blue-200 dark:border-blue-800/70 bg-blue-50/60 dark:bg-blue-950/25 text-slate-700 dark:text-zinc-200'
      }`}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex items-start gap-2">
          <AlertTriangle
            className={`h-4 w-4 shrink-0 mt-0.5 ${
              mode === 'error'
                ? 'text-amber-600 dark:text-amber-400'
                : 'text-blue-600 dark:text-blue-400'
            }`}
          />
          <div className="space-y-0.5">
            <div className="font-semibold">
              {mode === 'error'
                ? `OAuth 客户端所属 GCP 项目${projectNum ? `（${projectNum}）` : ''}尚未启用所需 API 开关`
                : `提示：OAuth 客户端所属 GCP 项目${projectNum ? `（${projectNum}）` : ''}需先开启以下 API 开关`}
            </div>
            <div className="text-[11px] opacity-85 leading-relaxed">
              {mode === 'error'
                ? '网页 OAuth 权限已正常获取，但 Google 要求先在客户端宿主项目控制台手动点开下列 API（只需开这一次，无需重新 OAuth 授权，开启后等约 1 分钟再点重试）：'
                : '网页 OAuth 授权只授予账号访问权限，无法自动替宿主项目开启服务开关；请先为下方 API 逐个点一次「启用 / ENABLE」（只需开这一次，之后自动新建的子项目会由程序自动开启）：'}
            </div>
          </div>
        </div>
        {onDismiss && (
          <button
            type="button"
            onClick={onDismiss}
            className="text-[11px] text-slate-500 hover:text-slate-800 dark:text-zinc-400 dark:hover:text-zinc-100 shrink-0"
          >
            收起
          </button>
        )}
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
        {GCP_REQUIRED_APIS.map((item) => {
          const isFailed = failedApi === item.id;
          const isOrgHighlight = Boolean(item.optionalForOrg && highlightOrgGroup);
          return (
            <a
              key={item.id}
              href={buildUrl(item.id)}
              target="_blank"
              rel="noreferrer"
              className={`group flex items-center justify-between gap-2 rounded-md border px-2.5 py-2 transition-colors ${
                isFailed
                  ? 'border-red-300 dark:border-red-700 bg-red-50/90 dark:bg-red-950/50 hover:bg-red-100/80 dark:hover:bg-red-950/70'
                  : isOrgHighlight
                    ? 'border-indigo-300 dark:border-indigo-700 bg-indigo-50/80 dark:bg-indigo-950/40 hover:bg-indigo-100/80'
                    : 'border-slate-200/90 dark:border-zinc-700/80 bg-white/90 dark:bg-zinc-900/80 hover:border-blue-400 dark:hover:border-blue-600'
              }`}
            >
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 font-medium text-[11px] text-slate-800 dark:text-zinc-100">
                  <span className="truncate">{item.label}</span>
                  {isFailed && (
                    <span className="shrink-0 rounded bg-red-600 px-1.5 py-0.5 text-[10px] font-semibold text-white">
                      本次缺失
                    </span>
                  )}
                  {!isFailed && item.optionalForOrg && (
                    <span className="shrink-0 rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[10px] text-slate-500 dark:text-zinc-400">
                      {highlightOrgGroup ? '群组必开' : '群组可选'}
                    </span>
                  )}
                </div>
                <div className="text-[10px] text-slate-500 dark:text-zinc-400 truncate">
                  {item.desc}
                </div>
              </div>
              <span className="inline-flex items-center gap-1 shrink-0 text-[11px] font-medium text-blue-600 dark:text-blue-400 group-hover:underline">
                去启用 <ExternalLink className="h-3 w-3" />
              </span>
            </a>
          );
        })}
      </div>

      {onRetry && (
        <div className="flex items-center justify-end gap-2 pt-0.5">
          <button
            type="button"
            disabled={retrying}
            onClick={onRetry}
            className={btnPrimaryCls}
          >
            {retrying ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5" />
            )}
            我已开启，重新读取 GCP 项目
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * Reusable 10-per-batch SA email copy panel (comma-separated for instant paste into groups.google.com).
 */
export function CopySaEmailsBox({
  emails,
  groupEmail,
  notify,
}: {
  emails: string[];
  groupEmail?: string;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [copiedKey, setCopiedKey] = useState('');

  const chunks = useMemo(() => {
    const out: string[][] = [];
    for (let i = 0; i < emails.length; i += 10) {
      out.push(emails.slice(i, i + 10));
    }
    return out;
  }, [emails]);

  const copyText = async (key: string, text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      notify('success', `已复制 ${label}`);
      setTimeout(() => setCopiedKey((cur) => (cur === key ? '' : cur)), 1800);
    } catch {
      notify('error', '浏览器剪贴板写入失败，请手动选中文本框复制');
    }
  };

  if (emails.length === 0) {
    return (
      <div className="text-xs text-slate-500 dark:text-zinc-400 py-2">
        暂无可复制的 Service Account 邮箱。
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="text-xs text-slate-600 dark:text-zinc-300">
          共 <span className="font-semibold text-slate-900 dark:text-zinc-100">{emails.length}</span>{' '}
          个 SA 邮箱，已按 Google 免费群组单次上限拆分为{' '}
          <span className="font-semibold text-indigo-600 dark:text-indigo-400">{chunks.length}</span>{' '}
          批（每批最多 10 个，英文逗号分隔，可直接粘贴至添加成员框）。
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void copyText('all', emails.join(', '), `全部 ${emails.length} 个邮箱`)}
            className={btnSecondaryCls}
          >
            {copiedKey === 'all' ? (
              <Check className="h-3.5 w-3.5 text-emerald-600" />
            ) : (
              <Copy className="h-3.5 w-3.5" />
            )}
            复制全部 ({emails.length})
          </button>
          <a
            href="https://groups.google.com"
            target="_blank"
            rel="noopener noreferrer"
            className={btnSecondaryCls}
          >
            <ExternalLink className="h-3.5 w-3.5" />
            打开 Google Groups
          </a>
        </div>
      </div>

      {groupEmail && (
        <div className="rounded-lg border border-indigo-200/70 dark:border-indigo-800/60 bg-indigo-50/50 dark:bg-indigo-950/25 px-3 py-2 text-xs text-indigo-800 dark:text-indigo-200 flex flex-wrap items-center justify-between gap-2">
          <span>
            目标群组邮箱：<span className="font-mono font-semibold">{groupEmail}</span>
          </span>
          <button
            type="button"
            onClick={() => void copyText('group', groupEmail, '群组邮箱')}
            className="inline-flex items-center gap-1 rounded border border-indigo-300/80 dark:border-indigo-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] font-medium text-indigo-700 dark:text-indigo-300 hover:bg-indigo-50 dark:hover:bg-indigo-950/60"
          >
            {copiedKey === 'group' ? <Check className="h-3 w-3" /> : <Copy className="h-3 w-3" />}
            复制群组邮箱
          </button>
        </div>
      )}

      <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
        {chunks.map((chunk, idx) => {
          const key = `chunk-${idx}`;
          const start = idx * 10 + 1;
          const end = idx * 10 + chunk.length;
          const joined = chunk.join(', ');
          return (
            <div
              key={key}
              className="rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-2.5 space-y-1.5"
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-semibold text-slate-700 dark:text-zinc-200">
                  第 {idx + 1} 批（#{start}～#{end}，共 {chunk.length} 个）
                </span>
                <button
                  type="button"
                  onClick={() => void copyText(key, joined, `第 ${idx + 1} 批 (${chunk.length} 个)`)}
                  className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:border-indigo-400"
                >
                  {copiedKey === key ? (
                    <Check className="h-3 w-3 text-emerald-600" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                  {copiedKey === key ? '已复制' : '一键复制本批'}
                </button>
              </div>
              <textarea
                readOnly
                rows={3}
                value={joined}
                onFocus={(e) => e.currentTarget.select()}
                className="w-full rounded border border-slate-200/80 dark:border-zinc-800 bg-white dark:bg-zinc-950 px-2 py-1.5 font-mono text-[11px] text-slate-600 dark:text-zinc-300 resize-none focus:outline-none focus:ring-1 focus:ring-indigo-500"
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}

function scopeTags(acc: GoogleAccount): string[] {
  const raw = (acc.oauth_scopes || '').toLowerCase();
  const tags: string[] = [];
  if (raw.includes('cloud-platform')) tags.push('GCP建号');
  if (raw.includes('admin.directory.group') || raw.includes('cloud-identity.groups')) {
    tags.push('组织群组');
  }
  if (raw.includes('/auth/drive') && !raw.includes('drive.readonly')) tags.push('Drive读写');
  else if (raw.includes('drive.readonly')) tags.push('Drive只读');
  return tags;
}

export function SaAutoProvisionTab({
  accounts,
  pools,
  drives,
  onOpenAddOAuth,
  onRefreshAll,
  notify,
}: {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  drives: DriveRecord[];
  onOpenAddOAuth: (scopeMode: string) => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const oauthAccounts = useMemo(
    () => accounts.filter((a) => (a.auth_type || 'oauth') === 'oauth'),
    [accounts]
  );
  const teamDrives = useMemo(
    () => drives.filter((d) => d.is_team_drive && d.drive_id !== 'root'),
    [drives]
  );

  // Step 1: SA Source
  const [sourceMode, setSourceMode] = useState<'generate' | 'existing_pool'>('generate');
  const gcpCapableAccounts = useMemo(
    () =>
      oauthAccounts.filter((a) =>
        (a.oauth_scopes || '').toLowerCase().includes('cloud-platform')
      ),
    [oauthAccounts]
  );
  const [gcpAccountId, setGcpAccountId] = useState<string>(
    () => gcpCapableAccounts[0]?.id || ''
  );
  const selectedGcpAccount = useMemo(
    () => oauthAccounts.find((a) => a.id === gcpAccountId),
    [oauthAccounts, gcpAccountId]
  );
  const selectedGcpHasScope = Boolean(
    selectedGcpAccount &&
      (selectedGcpAccount.oauth_scopes || '').toLowerCase().includes('cloud-platform')
  );
  const [projects, setProjects] = useState<GcpProjectBrief[]>([]);
  const [loadingProjects, setLoadingProjects] = useState(false);
  const [gcpApiError, setGcpApiError] = useState('');
  const [showHostApiLinks, setShowHostApiLinks] = useState(false);
  const [createNewProject, setCreateNewProject] = useState(false);
  const [projectId, setProjectId] = useState('');
  const [newProjectName, setNewProjectName] = useState('StrmFlow SA Pool');
  const [saCount, setSaCount] = useState(20);
  const [saPrefix, setSaPrefix] = useState('sf-sa');
  const [readOnlyLock, setReadOnlyLock] = useState(true);
  const [targetPoolId, setTargetPoolId] = useState('');
  const [newPoolName, setNewPoolName] = useState('');

  // Existing pool mode
  const [existingPoolId, setExistingPoolId] = useState(pools[0]?.id || '');
  const [poolEmailsPreview, setPoolEmailsPreview] = useState<string[] | null>(null);
  const [loadingPoolEmails, setLoadingPoolEmails] = useState(false);

  // Step 2: 3-Mode Auth
  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>('free_group');
  const [orgGroupAccountId, setOrgGroupAccountId] = useState<string>(() => {
    const withOrg = oauthAccounts.find((a) => {
      const s = (a.oauth_scopes || '').toLowerCase();
      return s.includes('admin.directory.group') || s.includes('cloud-identity.groups');
    });
    return withOrg?.id || '';
  });
  const [groupEmail, setGroupEmail] = useState('');
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);

  // Drive admin is OPTIONAL for org_group / free_group (empty => manual add group to Shared Drive)
  const [driveAdminAccountId, setDriveAdminAccountId] = useState('');
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(() =>
    teamDrives.map((d) => d.drive_id)
  );
  const [driveRole, setDriveRole] = useState<'reader' | 'fileOrganizer' | 'contributor'>('reader');
  const [driveChecks, setDriveChecks] = useState<DriveAdminCheckItem[]>([]);
  const [checkingDrives, setCheckingDrives] = useState(false);
  const [freeGroups, setFreeGroups] = useState<
    { email: string; drive_names: string[]; source: string; manage_url: string }[]
  >([]);
  const [loadingFreeGroups, setLoadingFreeGroups] = useState(false);

  const handleLoadFreeGroups = async (adminAccId = '', showToast = false) => {
    setLoadingFreeGroups(true);
    try {
      const list = await api.listFreeGroups(adminAccId);
      setFreeGroups(list);
      if (showToast) {
        notify(
          list.length > 0 ? 'success' : 'info',
          list.length > 0
            ? `已读取 ${list.length} 个已有免费群组（来自共享盘权限反查/本地历史）`
            : '暂未在已录入共享盘权限或本地历史中发现 @googlegroups.com 群组，可点击「查看我的免费群」直接查询'
        );
      }
    } catch (e: any) {
      if (showToast) notify('error', e?.message || '反查免费群组失败');
    } finally {
      setLoadingFreeGroups(false);
    }
  };

  useEffect(() => {
    if (authMode === 'free_group') {
      void handleLoadFreeGroups(driveAdminAccountId, false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [authMode, driveAdminAccountId]);

  // Execution state
  const [running, setRunning] = useState(false);
  const [report, setReport] = useState<SaProvisionRunReport | null>(null);

  const selectedProject = useMemo(
    () => projects.find((p) => p.project_id === projectId),
    [projects, projectId]
  );
  const existingSaInProject = selectedProject?.existing_sa_count ?? 0;
  const projectedProjectSas = createNewProject ? saCount : existingSaInProject + saCount;

  const handleLoadProjects = async (inspectPid = '') => {
    if (!gcpAccountId) {
      notify('error', '请先选择一个 GCP OAuth 账号');
      return;
    }
    setLoadingProjects(true);
    setGcpApiError('');
    try {
      const list = await api.listGcpProjects(gcpAccountId, inspectPid);
      setProjects(list);
      if (!inspectPid && list.length > 0 && !projectId) {
        setProjectId(list[0].project_id);
      }
      notify('success', `已读取 ${list.length} 个活跃 GCP 项目`);
    } catch (e: any) {
      const msg = e?.message || '读取 GCP 项目失败';
      if (isGcpApiDisabledError(msg)) {
        setGcpApiError(msg);
      }
      notify('error', msg);
    } finally {
      setLoadingProjects(false);
    }
  };

  const handleLoadExistingPoolEmails = async (pid: string) => {
    if (!pid) return;
    setLoadingPoolEmails(true);
    try {
      const res = await api.getPoolSaEmails(pid);
      setPoolEmailsPreview(res.emails);
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setLoadingPoolEmails(false);
    }
  };

  const handleCheckDrives = async () => {
    if (!driveAdminAccountId) {
      notify('error', '请先选择共享盘管理员 OAuth 账号后再执行水位预检');
      return;
    }
    setCheckingDrives(true);
    try {
      const items = await api.checkSaProvisionDrives({
        drive_admin_account_id: driveAdminAccountId,
        drive_ids: selectedDriveIds.length > 0 ? selectedDriveIds : undefined,
        pool_id: sourceMode === 'existing_pool' ? existingPoolId : targetPoolId || undefined,
      });
      setDriveChecks(items);
      notify('success', `已完成 ${items.length} 个共享盘的管理权限与 600 成员水位预检`);
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setCheckingDrives(false);
    }
  };

  const toggleDrive = (did: string) => {
    setSelectedDriveIds((prev) =>
      prev.includes(did) ? prev.filter((x) => x !== did) : [...prev, did]
    );
  };

  const handleRun = async () => {
    if (sourceMode === 'generate') {
      if (!gcpAccountId) {
        notify('error', '请选择用于创建 SA 的 GCP OAuth 账号');
        return;
      }
      if (!createNewProject && !projectId.trim()) {
        notify('error', '请先读取并选择一个 GCP 项目，或勾选「新建 GCP 项目」');
        return;
      }
    } else if (!existingPoolId) {
      notify('error', '请选择一个已有 SA 号池');
      return;
    }

    if (authMode === 'org_group') {
      if (!orgGroupAccountId) {
        notify('error', '域名组织群组模式请选择域名群组管理员 OAuth 账号');
        return;
      }
      if (!groupEmail.trim()) {
        notify('error', '请填写目标域名群组邮箱（例如 sa-pool@your-domain.com）');
        return;
      }
    }
    if (authMode === 'direct_sa') {
      if (!driveAdminAccountId) {
        notify('error', '管理员直加 SA 模式必须选择共享盘管理员 OAuth 账号');
        return;
      }
      if (selectedDriveIds.length === 0) {
        notify('error', '请至少勾选 1 个目标共享盘');
        return;
      }
    }

    setRunning(true);
    setReport(null);
    try {
      const res = await api.runSaProvision({
        generate_sas: sourceMode === 'generate',
        gcp_account_id: sourceMode === 'generate' ? gcpAccountId : '',
        project_id: sourceMode === 'generate' ? projectId.trim() : '',
        create_new_project: sourceMode === 'generate' ? createNewProject : false,
        new_project_name: newProjectName.trim(),
        sa_count: saCount,
        sa_name_prefix: saPrefix.trim() || 'sf-sa',
        read_only_lock: readOnlyLock,
        pool_id: sourceMode === 'generate' ? targetPoolId : existingPoolId,
        new_pool_name: sourceMode === 'generate' && !targetPoolId ? newPoolName.trim() : '',
        auth_mode: authMode,
        org_group_account_id: authMode === 'org_group' ? orgGroupAccountId : '',
        group_email: groupEmail.trim(),
        group_name: groupName.trim(),
        create_group_if_missing: createGroupIfMissing,
        drive_admin_account_id: driveAdminAccountId,
        drive_ids: driveAdminAccountId ? selectedDriveIds : [],
        drive_role: driveRole,
        grant_group_to_drives: Boolean(driveAdminAccountId && selectedDriveIds.length > 0),
      });
      setReport(res);
      const disabledErr = res.errors.find((err) => isGcpApiDisabledError(err));
      if (disabledErr) {
        setGcpApiError(disabledErr);
      }
      await onRefreshAll();
      if (res.errors.length === 0) {
        notify('success', '全自动 SA 签发/授权流程执行完成');
      } else {
        notify('info', `任务已结束，共 ${res.errors.length} 条告警或错误，请查看下方回执`);
      }
    } catch (e: any) {
      const msg = e?.message || '执行失败';
      if (isGcpApiDisabledError(msg)) {
        setGcpApiError(msg);
      }
      notify('error', msg);
    } finally {
      setRunning(false);
    }
  };

  const runButtonLabel = useMemo(() => {
    if (running) return '正在温和执行中（可在右上角任务抽屉暂停/停止）...';
    const prefix = sourceMode === 'generate' ? `签发 ${saCount} 个 SA` : '读取所选号池 SA';
    if (authMode === 'generate_only') return `开始${prefix}（仅入池不授权）`;
    if (authMode === 'org_group') {
      return driveAdminAccountId
        ? `${prefix} + 自动拉入域名群组 + 授权 ${selectedDriveIds.length} 个网盘`
        : `${prefix} + 自动拉入域名群组（网盘加群留待手动）`;
    }
    if (authMode === 'free_group') {
      return driveAdminAccountId
        ? `${prefix} + 生成分批复制 + 自动加免费群组到 ${selectedDriveIds.length} 个网盘`
        : `${prefix} + 生成 10 个一批复制清单（手动加群）`;
    }
    return `${prefix} + 管理员直加到 ${selectedDriveIds.length} 个共享盘`;
  }, [running, sourceMode, saCount, authMode, driveAdminAccountId, selectedDriveIds.length]);

  const driveCheckMap = useMemo(() => {
    const m = new Map<string, DriveAdminCheckItem>();
    driveChecks.forEach((c) => m.set(c.drive_id, c));
    return m;
  }, [driveChecks]);

  return (
    <div className="space-y-4">
      {/* Architecture Tip Banner */}
      <div className="rounded-xl border border-indigo-200/80 dark:border-indigo-800/60 bg-indigo-50/50 dark:bg-indigo-950/25 px-4 py-3 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-0.5">
          <div className="font-semibold text-indigo-800 dark:text-indigo-200 flex items-center gap-1.5">
            <Sparkles className="h-3.5 w-3.5" />
            双账号解耦 · 100% 官方 REST API（零网页爬虫、零验证码、内置温和节流）
          </div>
          <div className="text-[11px] text-slate-600 dark:text-zinc-400">
            「GCP 建号账号（A）」与「共享盘管理员（B）」「域名群组管理员（C）」完全解耦；群组模式下可不填管理员账号，把“加群组到共享盘”留给自己手动操作。
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() => onOpenAddOAuth('gcp_sa_builder')}
            className={btnSecondaryCls}
          >
            + 授权 GCP 建号账号
          </button>
          <button
            type="button"
            onClick={() => onOpenAddOAuth('org_group_admin')}
            className={btnSecondaryCls}
          >
            + 授权域名群组管理员
          </button>
          <button
            type="button"
            onClick={() => onOpenAddOAuth('readwrite')}
            className={btnSecondaryCls}
          >
            + 授权共享盘管理员
          </button>
        </div>
      </div>

      {/* Step 1: SA Source */}
      <Panel
        title="步骤 1 · SA 来源配置"
        right={
          <div className="inline-flex rounded-lg border border-slate-200 dark:border-zinc-700 bg-slate-100/80 dark:bg-zinc-900 p-0.5 text-xs">
            <button
              type="button"
              onClick={() => setSourceMode('generate')}
              className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                sourceMode === 'generate'
                  ? 'bg-white dark:bg-zinc-800 text-indigo-600 dark:text-indigo-400 shadow-xs'
                  : 'text-slate-600 dark:text-zinc-400'
              }`}
            >
              自动新建 SA
            </button>
            <button
              type="button"
              onClick={() => setSourceMode('existing_pool')}
              className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                sourceMode === 'existing_pool'
                  ? 'bg-white dark:bg-zinc-800 text-indigo-600 dark:text-indigo-400 shadow-xs'
                  : 'text-slate-600 dark:text-zinc-400'
              }`}
            >
              使用已有号池 ({pools.length})
            </button>
          </div>
        }
      >
        {sourceMode === 'generate' ? (
          <div className="space-y-1">
            <FormRow
              label="GCP 建号账号 (A)"
              required
              tip="用哪一个 Gmail/Google 账号名下的 GCP 项目批量创建 SA（需使用含 cloud-platform 权限的 OAuth 授权）"
            >
              <div className="space-y-2">
                <div className="flex flex-wrap gap-2">
                  <FieldSelect
                    value={gcpAccountId}
                    onChange={(e) => {
                      setGcpAccountId(e.target.value);
                      setProjects([]);
                      setProjectId('');
                    }}
                    className={`${selectCls} flex-1 min-w-[220px]`}
                  >
                    <option value="">
                      {gcpCapableAccounts.length > 0
                        ? '-- 请选择带 [GCP建号] 权限的 OAuth 账号 --'
                        : '-- 暂无 GCP 建号账号，请先点击下方授权 --'}
                    </option>
                    {oauthAccounts.map((a) => {
                      const tags = scopeTags(a);
                      return (
                        <option key={a.id} value={a.id}>
                          {a.name} ({a.email})
                          {tags.length > 0 ? ` [${tags.join('/')}]` : ' [仅旧Drive权限]'}
                        </option>
                      );
                    })}
                  </FieldSelect>
                  <button
                    type="button"
                    disabled={!gcpAccountId || loadingProjects}
                    onClick={() => void handleLoadProjects()}
                    className={btnSecondaryCls}
                  >
                    {loadingProjects ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="h-3.5 w-3.5" />
                    )}
                    读取 GCP 项目
                  </button>
                </div>
                {(!gcpAccountId || !selectedGcpHasScope) && (
                  <div className="rounded-lg border border-amber-200 dark:border-amber-800/70 bg-amber-50/70 dark:bg-amber-950/30 px-3 py-2 text-xs text-amber-800 dark:text-amber-300 flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-start gap-2">
                      <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                      <span>
                        {gcpCapableAccounts.length === 0
                          ? '当前库里尚未授权带 GCP 建号权限 (cloud-platform) 的 OAuth 账号；现有的普通 Drive 账号无法调用 Google Cloud 创建 SA。'
                          : '当前选中的账号未检测到 [GCP建号] 权限（可能是旧版仅 Drive 令牌），直接建号可能会返回 403 Scope 不足。'}
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => onOpenAddOAuth('gcp_sa_builder')}
                      className={btnPrimaryCls}
                    >
                      立即授权 GCP 建号账号
                    </button>
                  </div>
                )}
                {gcpApiError && (
                  <GcpApiEnableCard
                    mode="error"
                    errorText={gcpApiError}
                    clientId={selectedGcpAccount?.client_id || ''}
                    highlightOrgGroup={authMode === 'org_group'}
                    retrying={loadingProjects}
                    onRetry={() => void handleLoadProjects()}
                    onDismiss={() => setGcpApiError('')}
                  />
                )}
                {!gcpApiError && selectedGcpAccount && selectedGcpHasScope && (
                  <div className="space-y-2">
                    <button
                      type="button"
                      onClick={() => setShowHostApiLinks((v) => !v)}
                      className="inline-flex items-center gap-1 text-[11px] text-blue-600 dark:text-blue-400 hover:underline"
                    >
                      <ExternalLink className="h-3 w-3" />
                      {showHostApiLinks
                        ? '收起宿主 GCP 项目必开 API 快捷链接'
                        : '首次使用？查看 OAuth 客户端所属 GCP 项目必开 API 一键启用链接'}
                    </button>
                    {showHostApiLinks && (
                      <GcpApiEnableCard
                        mode="proactive"
                        clientId={selectedGcpAccount.client_id || ''}
                        highlightOrgGroup={authMode === 'org_group'}
                        onDismiss={() => setShowHostApiLinks(false)}
                      />
                    )}
                  </div>
                )}
              </div>
            </FormRow>

            <FormRow label="目标 GCP 项目" required group>
              <div className="space-y-2">
                <div className="flex items-center gap-4">
                  <Switch
                    checked={createNewProject}
                    onChange={setCreateNewProject}
                    label="自动新建一个独立的 GCP 项目（单项目已有 ≥30 SA 时推荐开启）"
                  />
                </div>
                {createNewProject ? (
                  <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                    <input
                      value={newProjectName}
                      onChange={(e) => setNewProjectName(e.target.value)}
                      placeholder="新项目显示名，如 StrmFlow Pool 2"
                      className={inputCls}
                    />
                    <input
                      value={projectId}
                      onChange={(e) => setProjectId(e.target.value)}
                      placeholder="自定义 Project ID（留空自动生成全局唯一 ID）"
                      className={`${inputCls} font-mono text-xs`}
                    />
                  </div>
                ) : (
                  <div className="flex flex-wrap gap-2">
                    {projects.length > 0 ? (
                      <select
                        value={projectId}
                        onChange={(e) => {
                          const pid = e.target.value;
                          setProjectId(pid);
                          const found = projects.find((p) => p.project_id === pid);
                          if (found && found.existing_sa_count == null) {
                            void handleLoadProjects(pid);
                          }
                        }}
                        className={`${selectCls} flex-1 font-mono text-xs`}
                      >
                        <option value="">-- 请选择 GCP 项目 --</option>
                        {projects.map((p) => (
                          <option key={p.project_id} value={p.project_id}>
                            {p.project_id} · {p.name}
                            {p.existing_sa_count != null
                              ? ` (已有 ${p.existing_sa_count} SA)`
                              : ''}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <input
                        value={projectId}
                        onChange={(e) => setProjectId(e.target.value)}
                        placeholder="点击上方「读取 GCP 项目」自动拉取，或直接手填 Project ID"
                        className={`${inputCls} flex-1 font-mono text-xs`}
                      />
                    )}
                    {selectedProject && selectedProject.drive_api_enabled != null && (
                      <span
                        className={`inline-flex items-center rounded-md border px-2.5 text-xs ${
                          selectedProject.drive_api_enabled
                            ? 'border-emerald-200 bg-emerald-50 text-emerald-700 dark:border-emerald-800 dark:bg-emerald-950/40 dark:text-emerald-300'
                            : 'border-amber-200 bg-amber-50 text-amber-700 dark:border-amber-800 dark:bg-amber-950/40 dark:text-amber-300'
                        }`}
                      >
                        Drive API {selectedProject.drive_api_enabled ? '已启用' : '将自动启用'}
                      </span>
                    )}
                  </div>
                )}
              </div>
            </FormRow>

            <FormRow
              label="签发数量与风控水位"
              required
              tip="Google GCP 单项目硬上限 100 个 SA；个人免费号推荐单项目 20～30 个最稳妥，超过 50 个建议分第二个项目"
            >
              <div className="space-y-2">
                <div className="flex flex-wrap items-center gap-2">
                  {[10, 15, 20, 25, 30].map((n) => (
                    <button
                      key={n}
                      type="button"
                      onClick={() => setSaCount(n)}
                      className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                        saCount === n
                          ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                          : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-slate-300'
                      }`}
                    >
                      {n} 个
                    </button>
                  ))}
                  <FieldInput
                    type="number"
                    min={1}
                    max={100}
                    value={saCount}
                    onChange={(e) => setSaCount(Math.max(1, Math.min(100, Number(e.target.value) || 1)))}
                    className={`${inputCls} w-24 font-mono text-xs`}
                  />
                  <span className="text-xs text-slate-500 dark:text-zinc-400">
                    预计温和耗时 ≈ {Math.ceil(saCount * 1.6)} 秒
                  </span>
                </div>

                {projectedProjectSas > 50 ? (
                  <div className="rounded-lg border border-red-200 dark:border-red-800/70 bg-red-50/70 dark:bg-red-950/30 px-3 py-2 text-xs text-red-700 dark:text-red-300 flex items-start gap-2">
                    <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                    <div>
                      高风控预警：该项目签发后 SA 总数将达到{' '}
                      <b>{projectedProjectSas} 个</b>（超过 50 个安全建议线），容易触发 GCP 滥用审查或项目冻结！强烈建议勾选上方「新建 GCP 项目」分摊。
                    </div>
                  </div>
                ) : projectedProjectSas > 30 ? (
                  <div className="rounded-lg border border-amber-200 dark:border-amber-800/70 bg-amber-50/70 dark:bg-amber-950/30 px-3 py-2 text-xs text-amber-800 dark:text-amber-300 flex items-start gap-2">
                    <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                    <div>
                      中等水位提示：该项目签发后 SA 总数将达 <b>{projectedProjectSas} 个</b>
                      （个人账号单项目推荐 20～30 个，如需继续扩容建议分项目创建）。
                    </div>
                  </div>
                ) : (
                  <div className="text-[11px] text-emerald-700 dark:text-emerald-400">
                    ✓ 安全水位：该项目签发后预计 {projectedProjectSas} 个 SA（位于 20～30 推荐甜蜜点内）。
                  </div>
                )}
              </div>
            </FormRow>

            <FormRow label="前缀与归属号池" group>
              <div className="grid grid-cols-1 md:grid-cols-3 gap-2">
                <input
                  value={saPrefix}
                  onChange={(e) => setSaPrefix(e.target.value)}
                  placeholder="SA ID 前缀，如 sf-sa"
                  className={`${inputCls} font-mono text-xs`}
                />
                <select
                  value={targetPoolId}
                  onChange={(e) => setTargetPoolId(e.target.value)}
                  className={selectCls}
                >
                  <option value="">自动新建号池</option>
                  {pools.map((p) => (
                    <option key={p.id} value={p.id}>
                      并入已有号池：{p.name} ({p.account_ids.length} 成员)
                    </option>
                  ))}
                </select>
                {!targetPoolId && (
                  <input
                    value={newPoolName}
                    onChange={(e) => setNewPoolName(e.target.value)}
                    placeholder="新号池名称（留空自动命名）"
                    className={inputCls}
                  />
                )}
              </div>
            </FormRow>

            <FormRow
              label="本地只读安全锁"
              tip="开启后即使云端授予内容管理员，StrmFlow 本地仍拒绝写入/删除，防止误操作；需要云端去重或回传元数据时可随时关闭"
            >
              <div className="pt-1">
                <Switch
                  checked={readOnlyLock}
                  onChange={setReadOnlyLock}
                  label="新签发的 SA 默认启用本地只读安全锁"
                />
              </div>
            </FormRow>
          </div>
        ) : (
          <div className="space-y-3">
            <FormRow label="选择已有 SA 号池" required>
              <div className="flex flex-wrap gap-2">
                <FieldSelect
                  value={existingPoolId}
                  onChange={(e) => {
                    setExistingPoolId(e.target.value);
                    setPoolEmailsPreview(null);
                  }}
                  className={`${selectCls} flex-1`}
                >
                  <option value="">-- 请选择号池 --</option>
                  {pools.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} ({p.account_ids.length} 个成员)
                    </option>
                  ))}
                </FieldSelect>
                <button
                  type="button"
                  disabled={!existingPoolId || loadingPoolEmails}
                  onClick={() => void handleLoadExistingPoolEmails(existingPoolId)}
                  className={btnSecondaryCls}
                >
                  {loadingPoolEmails ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Copy className="h-3.5 w-3.5" />
                  )}
                  展开 10 个一批邮箱复制
                </button>
              </div>
            </FormRow>
            {poolEmailsPreview && (
              <div className="rounded-lg border border-slate-200 dark:border-zinc-800 p-3 bg-white dark:bg-zinc-950/60">
                <CopySaEmailsBox
                  emails={poolEmailsPreview}
                  groupEmail={groupEmail.trim() || undefined}
                  notify={notify}
                />
              </div>
            )}
          </div>
        )}
      </Panel>

      {/* Step 2: 3 Authorization Modes */}
      <Panel title="步骤 2 · 选择共享盘授权模式（三模式全支持 · 群组可跳过管理员手动加盘）">
        <div className="space-y-4">
          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-2.5">
            {(
              [
                {
                  key: 'org_group',
                  title: '模式 1 · 域名组织群组',
                  badge: '最稳全自动',
                  badgeCls:
                    'bg-emerald-50 text-emerald-700 border-emerald-200 dark:bg-emerald-950/50 dark:text-emerald-300 dark:border-emerald-800',
                  desc: '自域名 Cloud Identity Free / Workspace，API 全自动拉 SA 入群（仅占共享盘 1 个名额）。可不填盘管理员，手动加群入盘。',
                },
                {
                  key: 'free_group',
                  title: '模式 2 · 免费 Google 群组',
                  badge: '零域名省名额',
                  badgeCls:
                    'bg-indigo-50 text-indigo-700 border-indigo-200 dark:bg-indigo-950/50 dark:text-indigo-300 dark:border-indigo-800',
                  desc: '无需域名！生成 10 个一批一键复制粘进 @googlegroups.com；共享盘管理员选填，不填则由你手动把群组加进网盘。',
                },
                {
                  key: 'direct_sa',
                  title: '模式 3 · 管理员直加 SA',
                  badge: '零群组全自动',
                  badgeCls:
                    'bg-sky-50 text-sky-700 border-sky-200 dark:bg-sky-950/50 dark:text-sky-300 dark:border-sky-800',
                  desc: '无需建群、无需域名，用共享盘管理员 API 逐个直加 SA（内置 600 成员水位保护与一键按池收回）。',
                },
                {
                  key: 'generate_only',
                  title: '仅建 SA 入池',
                  badge: '分步操作',
                  badgeCls:
                    'bg-slate-100 text-slate-600 border-slate-200 dark:bg-zinc-800 dark:text-zinc-300 dark:border-zinc-700',
                  desc: '只批量创建 SA 私钥并自动建池/并池，暂不操作任何群组或共享盘权限，随时可在「号池与调度」补授权。',
                },
              ] as const
            ).map((m) => {
              const active = authMode === m.key;
              return (
                <button
                  key={m.key}
                  type="button"
                  onClick={() => setAuthMode(m.key)}
                  className={`text-left rounded-xl border p-3 transition-all space-y-1.5 ${
                    active
                      ? 'border-indigo-500 ring-1 ring-indigo-500/40 bg-indigo-50/40 dark:bg-indigo-950/30'
                      : 'border-slate-200/90 dark:border-zinc-800 bg-white dark:bg-zinc-900/50 hover:border-slate-300 dark:hover:border-zinc-700'
                  }`}
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                      {m.title}
                    </span>
                    <span
                      className={`rounded-full border px-1.5 py-0.5 text-[10px] font-medium ${m.badgeCls}`}
                    >
                      {m.badge}
                    </span>
                  </div>
                  <p className="text-[11px] leading-relaxed text-slate-500 dark:text-zinc-400">
                    {m.desc}
                  </p>
                </button>
              );
            })}
          </div>

          {authMode === 'org_group' && (
            <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-1 bg-slate-50/40 dark:bg-zinc-900/40">
              <FormRow
                label="域名群组管理员 (C)"
                required
                tip="拥有 Cloud Identity Free / Workspace 群组管理权限的 OAuth 账号（需选择「域名组织群组管理」授权范围）"
              >
                <FieldSelect
                  value={orgGroupAccountId}
                  onChange={(e) => setOrgGroupAccountId(e.target.value)}
                  className={selectCls}
                >
                  <option value="">-- 请选择域名群组管理员 OAuth 账号 --</option>
                  {oauthAccounts.map((a) => {
                    const tags = scopeTags(a);
                    return (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email}){tags.length > 0 ? ` [${tags.join('/')}]` : ''}
                      </option>
                    );
                  })}
                </FieldSelect>
              </FormRow>
              <FormRow
                label="目标组织群组邮箱"
                required
                tip="例如 sa-pool@your-domain.com；请确保管理后台「Google 网上论坛」已开启允许外部成员"
               group>
                <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                  <input
                    value={groupEmail}
                    onChange={(e) => setGroupEmail(e.target.value)}
                    placeholder="sa-pool@your-domain.com"
                    className={`${inputCls} font-mono text-xs`}
                  />
                  <input
                    value={groupName}
                    onChange={(e) => setGroupName(e.target.value)}
                    placeholder="群组显示名（新建时使用）"
                    className={inputCls}
                  />
                </div>
              </FormRow>
              <FormRow label="群组不存在时">
                <div className="pt-1">
                  <Switch
                    checked={createGroupIfMissing}
                    onChange={setCreateGroupIfMissing}
                    label="自动调用 Admin Directory API 创建该群组并尝试开启外部成员"
                  />
                </div>
              </FormRow>
            </div>
          )}

          {authMode === 'free_group' && (() => {
            const geTrim = groupEmail.trim();
            const isFreeEmail = geTrim.toLowerCase().endsWith('@googlegroups.com') && geTrim.indexOf('@') > 0;
            const freeGroupSlug = isFreeEmail ? geTrim.slice(0, geTrim.indexOf('@')) : '';
            const scanAdminId = driveAdminAccountId || gcpAccountId;
            return (
              <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-2 bg-slate-50/40 dark:bg-zinc-900/40">
                <FormRow
                  label="已有 / 新建免费群邮箱 (选填)"
                  tip="Google 不提供个人免费群列举 API：可直接填已有 xxx@googlegroups.com 邮箱；或点「从共享盘反查」扫描已加进共享盘的免费群，或点「查看我的免费群」去官方列表找群名"
                >
                  <div className="space-y-2">
                    <div className="flex flex-wrap gap-2">
                      <FieldInput
                        value={groupEmail}
                        onChange={(e) => setGroupEmail(e.target.value)}
                        placeholder="填已有或新建的 xxx@googlegroups.com（留空也能生成复制清单）"
                        className={`${inputCls} font-mono text-xs flex-1 min-w-[240px]`}
                      />
                      <button
                        type="button"
                        disabled={loadingFreeGroups || !scanAdminId}
                        title={
                          scanAdminId
                            ? '通过 Google Drive API 反查已录入共享盘成员中的 @googlegroups.com 群组'
                            : '请先在下方选择共享盘管理员账号或上方选择 Google 账号'
                        }
                        onClick={() => void handleLoadFreeGroups(scanAdminId, true)}
                        className={btnSecondaryCls}
                      >
                        {loadingFreeGroups ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <RefreshCw className="h-3.5 w-3.5" />
                        )}
                        从共享盘反查已有群
                      </button>
                      <a
                        href={
                          isFreeEmail
                            ? `https://groups.google.com/g/${encodeURIComponent(freeGroupSlug)}/members`
                            : 'https://groups.google.com/my-groups'
                        }
                        target="_blank"
                        rel="noopener noreferrer"
                        className={btnSecondaryCls}
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                        {isFreeEmail ? '打开该群成员页' : '查看我的免费群'}
                      </a>
                    </div>

                    {freeGroups.length > 0 && (
                      <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                        <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                          点击选用已有免费群：
                        </span>
                        {freeGroups.map((fg) => {
                          const active = geTrim.toLowerCase() === fg.email.toLowerCase();
                          const drvLabel =
                            fg.drive_names.length > 0
                              ? `已在 ${fg.drive_names.slice(0, 2).join('、')}${fg.drive_names.length > 2 ? ` 等 ${fg.drive_names.length} 盘` : ''}`
                              : '历史使用';
                          return (
                            <button
                              key={fg.email}
                              type="button"
                              onClick={() => setGroupEmail(fg.email)}
                              className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] transition-colors ${
                                active
                                  ? 'border-indigo-500 bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-200 font-medium'
                                  : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:border-indigo-300'
                              }`}
                            >
                              <span className="font-mono">{fg.email}</span>
                              <span className="text-[10px] text-slate-400 dark:text-zinc-500">
                                · {drvLabel}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </FormRow>
              </div>
            );
          })()}

          {authMode !== 'generate_only' && (
            <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-2 bg-white dark:bg-zinc-900/30">
              <FormRow
                label={
                  authMode === 'direct_sa'
                    ? '共享盘管理员账号 (B)'
                    : '共享盘管理员 (B · 选填)'
                }
                required={authMode === 'direct_sa'}
                tip={
                  authMode === 'direct_sa'
                    ? '必须具有目标共享盘的「管理员 (Manager)」权限，且 OAuth 授权为读写范围'
                    : '留空则跳过自动加群到共享盘，由你手动把群组邮箱添加到共享盘；若选择管理员账号，StrmFlow 会自动将群组授权到勾选的共享盘'
                }
              >
                <div className="flex flex-wrap gap-2">
                  <FieldSelect
                    value={driveAdminAccountId}
                    onChange={(e) => {
                      setDriveAdminAccountId(e.target.value);
                      setDriveChecks([]);
                    }}
                    className={`${selectCls} flex-1 min-w-[240px]`}
                  >
                    <option value="">
                      {authMode === 'direct_sa'
                        ? '-- 请选择共享盘管理员 OAuth 账号 --'
                        : '不填写（手动将群组加入共享盘）'}
                    </option>
                    {oauthAccounts.map((a) => {
                      const tags = scopeTags(a);
                      return (
                        <option key={a.id} value={a.id}>
                          {a.name} ({a.email}){tags.length > 0 ? ` [${tags.join('/')}]` : ''}
                        </option>
                      );
                    })}
                  </FieldSelect>
                  {driveAdminAccountId && (
                    <button
                      type="button"
                      disabled={checkingDrives}
                      onClick={() => void handleCheckDrives()}
                      className={btnSecondaryCls}
                    >
                      {checkingDrives ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5 text-indigo-600" />
                      )}
                      预检共享盘成员水位
                    </button>
                  )}
                </div>
              </FormRow>

              {(authMode === 'direct_sa' || driveAdminAccountId) && (
                <>
                  <FormRow
                    label="授予共享盘角色"
                    tip="仅拉树与拉取元数据选「查看者」最安全；需要用 SA 并发云端去重或上传元数据时选「内容管理员」"
                   group>
                    <div className="flex flex-wrap gap-2">
                      {(
                        [
                          { key: 'reader', label: '查看者 (Viewer · 只读拉树/拉元数据)' },
                          { key: 'fileOrganizer', label: '内容管理员 (Content Manager · 可去重/回传)' },
                          { key: 'contributor', label: '贡献者 (Contributor · 仅可读/上传)' },
                        ] as const
                      ).map((r) => (
                        <button
                          key={r.key}
                          type="button"
                          onClick={() => setDriveRole(r.key)}
                          className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                            driveRole === r.key
                              ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                              : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-300'
                          }`}
                        >
                          {r.label}
                        </button>
                      ))}
                    </div>
                  </FormRow>

                  <FormRow label="目标共享盘" group>
                    {teamDrives.length === 0 ? (
                      <div className="text-xs text-slate-500">
                        暂无已添加的共享盘，请先在「账号列表」扫描并添加共享盘。
                      </div>
                    ) : (
                      <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
                        {teamDrives.map((d) => {
                          const checked = selectedDriveIds.includes(d.drive_id);
                          const chk = driveCheckMap.get(d.drive_id);
                          return (
                            <label
                              key={d.drive_id}
                              className={`flex items-start gap-2.5 rounded-lg border px-3 py-2 cursor-pointer transition-colors ${
                                checked
                                  ? 'border-indigo-400 bg-indigo-50/40 dark:border-indigo-700 dark:bg-indigo-950/25'
                                  : 'border-slate-200 dark:border-zinc-800 hover:bg-slate-50 dark:hover:bg-zinc-900/50'
                              }`}
                            >
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleDrive(d.drive_id)}
                                className="mt-0.5 rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
                              />
                              <div className="flex-1 min-w-0 space-y-0.5">
                                <div className="flex items-center justify-between gap-2">
                                  <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100 truncate">
                                    {d.drive_name}
                                  </span>
                                  {chk && (
                                    <span
                                      className={`text-[10px] font-mono px-1.5 py-0.5 rounded ${
                                        chk.error || !chk.can_manage_members
                                          ? 'bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300'
                                          : chk.total_members > 550
                                          ? 'bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300'
                                          : 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300'
                                      }`}
                                    >
                                      {chk.error
                                        ? '检测失败'
                                        : chk.can_manage_members
                                        ? `管理员✓ · ${chk.total_members}/600`
                                        : '非管理员✗'}
                                    </span>
                                  )}
                                </div>
                                <div className="text-[11px] font-mono text-slate-400 truncate">
                                  {d.drive_id}
                                  {chk && !chk.error && (
                                    <span className="ml-2 text-slate-500 dark:text-zinc-400">
                                      (群组 {chk.group_members} · 直加SA {chk.direct_sa_members} · 剩{' '}
                                      {chk.remaining_slots} 名额)
                                    </span>
                                  )}
                                </div>
                              </div>
                            </label>
                          );
                        })}
                      </div>
                    )}
                  </FormRow>
                </>
              )}

              {!driveAdminAccountId && authMode !== 'direct_sa' && (
                <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2 text-xs text-slate-600 dark:text-zinc-400 flex items-center gap-2">
                  <Users className="h-4 w-4 text-indigo-500 shrink-0" />
                  当前未填写共享盘管理员账号：StrmFlow 将跳过自动操作共享盘权限，执行完成后你只需把群组邮箱手动添加到目标共享盘即可。
                </div>
              )}
            </div>
          )}

          {/* Action Bar */}
          <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
            <div className="text-xs text-slate-500 dark:text-zinc-400 flex items-center gap-1.5">
              <Layers className="h-3.5 w-3.5" />
              全流程采用官方 REST API + 随机节流抖动；进行中可随时在右上角任务抽屉暂停或安全停止。
            </div>
            <button
              type="button"
              disabled={running}
              onClick={() => void handleRun()}
              className={btnPrimaryCls}
            >
              {running ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Play className="h-4 w-4" />
              )}
              {runButtonLabel}
            </button>
          </div>
        </div>
      </Panel>

      {/* Step 3: Live Execution Receipt & 10-per-batch Copy Cards */}
      {report && (
        <Panel
          title={
            <div className="flex flex-wrap items-center gap-2">
              <span>执行回执</span>
              <span className="rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] font-mono text-slate-600 dark:text-zinc-300">
                耗时 {(report.duration_ms / 1000).toFixed(1)}s
              </span>
              {report.cancelled && (
                <span className="rounded-full bg-amber-100 text-amber-800 px-2 py-0.5 text-[11px]">
                  已手动停止
                </span>
              )}
            </div>
          }
        >
          <div className="space-y-4">
            <div className="flex flex-wrap gap-2 text-xs">
              {report.created_sa_count > 0 && (
                <span className="rounded-full border border-emerald-200 bg-emerald-50 dark:border-emerald-800 dark:bg-emerald-950/40 px-2.5 py-1 text-emerald-700 dark:text-emerald-300 font-medium">
                  新签发 SA：{report.created_sa_count}
                </span>
              )}
              <span className="rounded-full border border-indigo-200 bg-indigo-50 dark:border-indigo-800 dark:bg-indigo-950/40 px-2.5 py-1 text-indigo-700 dark:text-indigo-300 font-medium">
                目标 SA 总数：{report.target_sa_emails.length}
              </span>
              {(report.group_members_added > 0 || report.group_members_skipped > 0) && (
                <span className="rounded-full border border-sky-200 bg-sky-50 dark:border-sky-800 dark:bg-sky-950/40 px-2.5 py-1 text-sky-700 dark:text-sky-300 font-medium">
                  群组拉人：+{report.group_members_added}（跳过 {report.group_members_skipped}）
                </span>
              )}
              {(report.drive_perms_created > 0 ||
                report.drive_perms_updated > 0 ||
                report.drive_perms_skipped > 0) && (
                <span className="rounded-full border border-purple-200 bg-purple-50 dark:border-purple-800 dark:bg-purple-950/40 px-2.5 py-1 text-purple-700 dark:text-purple-300 font-medium">
                  网盘权限：+{report.drive_perms_created} / 更新 {report.drive_perms_updated} / 跳过{' '}
                  {report.drive_perms_skipped}
                </span>
              )}
              {report.errors.length > 0 && (
                <span className="rounded-full border border-red-200 bg-red-50 dark:border-red-800 dark:bg-red-950/40 px-2.5 py-1 text-red-700 dark:text-red-300 font-medium">
                  告警/错误：{report.errors.length}
                </span>
              )}
            </div>

            {report.target_sa_emails.length > 0 && (
              <div className="rounded-xl border border-slate-200 dark:border-zinc-800 p-3.5 bg-white dark:bg-zinc-950/40">
                <CopySaEmailsBox
                  emails={report.target_sa_emails}
                  groupEmail={report.group_email || undefined}
                  notify={notify}
                />
              </div>
            )}

            {report.steps.length > 0 && (
              <div className="space-y-1.5">
                <div className="text-xs font-semibold text-slate-700 dark:text-zinc-300">
                  执行步骤明细
                </div>
                <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 divide-y divide-slate-100 dark:divide-zinc-800/70">
                  {report.steps.map((st, idx) => (
                    <div
                      key={idx}
                      className="px-3 py-2 text-xs flex items-start gap-2 text-slate-700 dark:text-zinc-300"
                    >
                      {st.ok ? (
                        <CheckCircle2 className="h-3.5 w-3.5 text-emerald-500 shrink-0 mt-0.5" />
                      ) : (
                        <XCircle className="h-3.5 w-3.5 text-red-500 shrink-0 mt-0.5" />
                      )}
                      <span>{st.message}</span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {report.errors.length > 0 && (
              <div className="rounded-lg border border-red-200/80 dark:border-red-800/70 bg-red-50/50 dark:bg-red-950/30 p-3 space-y-1">
                <div className="text-xs font-semibold text-red-700 dark:text-red-300">
                  错误与跳过的条目
                </div>
                <ul className="list-disc pl-4 space-y-0.5 text-xs text-red-700 dark:text-red-300">
                  {report.errors.map((err, i) => (
                    <li key={i}>{err}</li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        </Panel>
      )}
    </div>
  );
}
