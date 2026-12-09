import { useMemo, useState } from 'react';
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Layers,
  Loader2,
  Play,
  RefreshCw,
} from 'lucide-react';
import type {
  AccountPool,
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
  Toolbar,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from './UiPrimitives';
import { CopySaEmailsBox } from './accounts/CopySaEmailsBox';
import { GcpApiEnableCard, isGcpApiDisabledError } from './accounts/GcpApiEnableCard';
import { SaAuthModeConfigurator, type SaDriveRoleOption } from './accounts/SaAuthModeConfigurator';
import { SaProvisionReceipt } from './accounts/SaProvisionReceipt';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterSharedDrives,
  getAccountScopeTags,
  hasGcpScope,
} from './accounts/accountFilters';
import { getErrorMessage } from '../utils/error';

export { CopySaEmailsBox } from './accounts/CopySaEmailsBox';
export {
  GCP_REQUIRED_APIS,
  GcpApiEnableCard,
  extractDisabledApiFromError,
  extractGcpProjectFromClientOrError,
  isGcpApiDisabledError,
} from './accounts/GcpApiEnableCard';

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
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);

  // Step 1: SA Source
  const [sourceMode, setSourceMode] = useState<'generate' | 'existing_pool'>('generate');
  const gcpCapableAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);
  const [gcpAccountId, setGcpAccountId] = useState<string>(() => gcpCapableAccounts[0]?.id || '');
  const selectedGcpAccount = useMemo(
    () => oauthAccounts.find((a) => a.id === gcpAccountId),
    [oauthAccounts, gcpAccountId]
  );
  const selectedGcpHasScope = Boolean(selectedGcpAccount && hasGcpScope(selectedGcpAccount));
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
  const [orgGroupAccountId, setOrgGroupAccountId] = useState<string>(
    () => filterOrgGroupAccounts(accounts)[0]?.id || ''
  );
  const [groupEmail, setGroupEmail] = useState('');
  const [groupName, setGroupName] = useState('StrmFlow SA Pool');
  const [createGroupIfMissing, setCreateGroupIfMissing] = useState(true);

  // Drive admin is OPTIONAL for org_group / free_group (empty => manual add group to Shared Drive)
  const [driveAdminAccountId, setDriveAdminAccountId] = useState('');
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(() =>
    teamDrives.map((d) => d.drive_id)
  );
  const [driveRole, setDriveRole] = useState<SaDriveRoleOption>('reader');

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
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '读取 GCP 项目失败');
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
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setLoadingPoolEmails(false);
    }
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
    } catch (e: unknown) {
      const msg = getErrorMessage(e, '执行失败');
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

  return (
    <div className="space-y-4">
      <Toolbar
        left={
          <span className="text-xs text-ink-muted">通过官方 REST API 自动签发 SA 并归入号池</span>
        }
        right={
          <>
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
            <button
              type="button"
              onClick={() => setShowHostApiLinks((v) => !v)}
              className="inline-flex items-center gap-1 h-9 rounded-md px-2.5 text-xs font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors"
            >
              <span>API 检查</span>
              {showHostApiLinks ? (
                <ChevronDown className="h-3.5 w-3.5" />
              ) : (
                <ChevronRight className="h-3.5 w-3.5" />
              )}
            </button>
          </>
        }
      />

      {showHostApiLinks && !gcpApiError && (
        <GcpApiEnableCard
          mode="proactive"
          defaultExpanded
          clientId={selectedGcpAccount?.client_id || ''}
          highlightOrgGroup={authMode === 'org_group'}
          onDismiss={() => setShowHostApiLinks(false)}
        />
      )}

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
              tip="用于创建 SA 的 GCP OAuth 账号（需含 cloud-platform 权限）"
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
                      const tags = getAccountScopeTags(a);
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
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-start gap-2">
                      <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5 text-amber-500" />
                      <span>
                        {gcpCapableAccounts.length === 0
                          ? '尚未授权带 GCP 建号权限 (cloud-platform) 的 OAuth 账号。'
                          : '当前账号未检测到 [GCP建号] 权限，直接建号可能返回 403 Scope 不足。'}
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
                            {p.existing_sa_count != null ? ` (已有 ${p.existing_sa_count} SA)` : ''}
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
              tip="单项目硬上限 100 个 SA，推荐 20～30 个，超 50 个建议分项目"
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
                    onChange={(e) =>
                      setSaCount(Math.max(1, Math.min(100, Number(e.target.value) || 1)))
                    }
                    className={`${inputCls} w-24 font-mono text-xs`}
                  />
                  <span className="text-xs text-ink-muted">
                    预计温和耗时 ≈ {Math.ceil(saCount * 1.6)} 秒
                  </span>
                </div>

                {projectedProjectSas > 50 ? (
                  <div className="rounded-lg border border-red-200 dark:border-red-800/70 bg-red-50/70 dark:bg-red-950/30 px-3 py-2 text-xs text-red-700 dark:text-red-300 flex items-start gap-2">
                    <AlertTriangle className="h-4 w-4 shrink-0 mt-0.5" />
                    <div>
                      高风控预警：该项目签发后 SA 总数将达到 <b>{projectedProjectSas} 个</b>（超过
                      50 个安全建议线），容易触发 GCP 滥用审查或项目冻结！强烈建议勾选上方「新建 GCP
                      项目」分摊。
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
                  <div className="inline-flex items-center gap-1.5 text-[11px] text-emerald-700 dark:text-emerald-400">
                    <Check className="h-3.5 w-3.5 shrink-0" />
                    <span>
                      安全水位：该项目签发后预计 {projectedProjectSas} 个 SA（位于 20～30
                      推荐甜蜜点内）。
                    </span>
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
              tip="开启后本地拒绝写入与删除，需去重或回传元数据时可随时关闭"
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
      <Panel title="步骤 2 · 共享盘授权方式">
        <div className="space-y-4">
          <SaAuthModeConfigurator
            variant="wizard"
            oauthAccounts={oauthAccounts}
            teamDrives={teamDrives}
            authMode={authMode}
            onAuthModeChange={setAuthMode}
            orgGroupAccountId={orgGroupAccountId}
            onOrgGroupAccountIdChange={setOrgGroupAccountId}
            groupEmail={groupEmail}
            onGroupEmailChange={setGroupEmail}
            groupName={groupName}
            onGroupNameChange={setGroupName}
            createGroupIfMissing={createGroupIfMissing}
            onCreateGroupIfMissingChange={setCreateGroupIfMissing}
            driveAdminAccountId={driveAdminAccountId}
            onDriveAdminAccountIdChange={setDriveAdminAccountId}
            driveRole={driveRole}
            onDriveRoleChange={setDriveRole}
            selectedDriveIds={selectedDriveIds}
            onSelectedDriveIdsChange={setSelectedDriveIds}
            fallbackFreeGroupScanAccountId={gcpAccountId}
            checkPoolId={
              sourceMode === 'existing_pool' ? existingPoolId : targetPoolId || undefined
            }
            notify={notify}
          />

          {/* Action Bar */}
          <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
            <div className="text-xs text-ink-muted flex items-center gap-1.5">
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
      {report && <SaProvisionReceipt report={report} notify={notify} />}
    </div>
  );
}
