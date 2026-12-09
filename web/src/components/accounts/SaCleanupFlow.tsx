import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  CheckCircle2,
  ExternalLink,
  Loader2,
  RefreshCw,
  ShieldAlert,
  ShieldOff,
} from 'lucide-react';
import { api } from '../../api';
import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  OrgGroupBrief,
  SaCleanupReport,
} from '../../types';
import { CleanupStageList, CleanupStepRows } from '../CleanupStageList';
import {
  CopyButton,
  FieldInput,
  FieldSelect,
  FormRow,
  btnDangerCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  useConfirm,
} from '../UiPrimitives';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from './accountFilters';
import { useActiveJobPolling } from './useActiveJobPolling';
import { getErrorMessage } from '../../utils/error';

export interface SaCleanupFlowLayoutParts {
  content: React.ReactNode;
  busy: '' | 'preview' | 'execute';
  report: SaCleanupReport | null;
  handlePreview: () => Promise<void>;
  handleExecute: () => Promise<void>;
}

export interface SaCleanupFlowProps {
  targetMode: 'pool' | 'direct_sas';
  pool?: AccountPool;
  selectedSas?: GoogleAccount[];
  accounts: GoogleAccount[];
  pools?: AccountPool[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onTriggerJobPoll?: () => void;
  onCleaned: () => Promise<void>;
  onPoolDeleted?: () => void;
  onBusyChange?: (busy: boolean) => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
  renderLayout?: (parts: SaCleanupFlowLayoutParts) => React.ReactNode;
}

export function SaCleanupFlow({
  targetMode,
  pool,
  selectedSas = [],
  accounts,
  pools = [],
  drives,
  activeJobs = [],
  onTriggerJobPoll,
  onCleaned,
  onPoolDeleted,
  onBusyChange,
  notify,
  renderLayout,
}: SaCleanupFlowProps) {
  const confirmDialog = useConfirm();
  const isPoolMode = targetMode === 'pool';

  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const rwAdminAccounts = useMemo(() => filterRwAdminAccounts(accounts), [accounts]);
  const gcpAccounts = useMemo(() => filterGcpCapableAccounts(accounts), [accounts]);
  const orgGroupAccounts = useMemo(() => filterOrgGroupAccounts(accounts), [accounts]);
  const defaultDriveAdminId = useMemo(
    () =>
      isPoolMode
        ? findDefaultDriveAdminAccount(accounts)?.id || ''
        : rwAdminAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, accounts, rwAdminAccounts, oauthAccounts]
  );
  const sharedDrives = useMemo(
    () => filterSharedDrives(drives, isPoolMode),
    [drives, isPoolMode]
  );

  const affectedPools = useMemo(() => {
    if (isPoolMode) return [];
    const idSet = new Set(selectedSas.map((s) => s.id));
    return pools.filter((p) => p.account_ids.some((id) => idSet.has(id)));
  }, [isPoolMode, selectedSas, pools]);

  const initialDriveIds = useMemo(() => {
    if (isPoolMode && pool) {
      const bound = sharedDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
      return bound.length > 0 ? bound : sharedDrives.map((d) => d.drive_id);
    }
    return sharedDrives.map((d) => d.drive_id);
  }, [isPoolMode, pool, sharedDrives]);

  const [revokeDrive, setRevokeDrive] = useState(true);
  const [driveAdminId, setDriveAdminId] = useState(defaultDriveAdminId);
  const [selectedDriveIds, setSelectedDriveIds] = useState<string[]>(initialDriveIds);
  const [removeOrgMembers, setRemoveOrgMembers] = useState(false);
  const [deleteOrgGroup, setDeleteOrgGroup] = useState(false);
  const [groupEmail, setGroupEmail] = useState('');
  const [orgGroupAdminId, setOrgGroupAdminId] = useState(() => orgGroupAccounts[0]?.id || '');
  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const [loadingOrgGroups, setLoadingOrgGroups] = useState(false);
  const [freeGroups, setFreeGroups] = useState<
    { email: string; drive_names: string[]; source: string; manage_url: string }[]
  >([]);
  const [deleteGcpSas, setDeleteGcpSas] = useState(!isPoolMode);
  const [gcpAccountId, setGcpAccountId] = useState(
    () =>
      isPoolMode
        ? gcpAccounts[0]?.id || ''
        : gcpAccounts[0]?.id || oauthAccounts[0]?.id || ''
  );
  const [deleteLocalSas, setDeleteLocalSas] = useState(!isPoolMode);
  const [deletePool, setDeletePool] = useState(false);

  const [busy, setBusy] = useState<'' | 'preview' | 'execute'>('');
  const [report, setReport] = useState<SaCleanupReport | null>(null);
  const resultRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    onBusyChange?.(Boolean(busy));
  }, [busy, onBusyChange]);

  useEffect(() => () => onBusyChange?.(false), [onBusyChange]);

  useEffect(() => {
    if (isPoolMode || !driveAdminId) return;
    api
      .listFreeGroups(driveAdminId)
      .then((list) => setFreeGroups(list || []))
      .catch(() => {});
  }, [isPoolMode, driveAdminId]);

  const { activeJob, elapsedSec } = useActiveJobPolling({
    enabled: isPoolMode ? Boolean(busy) : busy === 'execute',
    activeJobs,
    onTriggerJobPoll,
    trackElapsed: isPoolMode,
    pollImmediately: true,
    preserveLastHit: !isPoolMode,
    matchJob: (jobs: ActiveJob[]) =>
      isPoolMode
        ? jobs.find((j) => j.kind === 'sa_provision' && j.action_label.includes('清理')) ||
          jobs.find((j) => j.kind === 'sa_provision') ||
          null
        : jobs.find((j) => j.kind === 'sa_cleanup'),
  });

  const isFreeGroupEmailInput = groupEmail.trim().toLowerCase().endsWith('@googlegroups.com');
  const freeGroupManageUrl = useMemo(() => {
    const low = groupEmail.trim().toLowerCase();
    if (low.endsWith('@googlegroups.com')) {
      const prefix = low.slice(0, -'@googlegroups.com'.length);
      if (prefix) return `https://groups.google.com/g/${prefix}/members`;
    }
    return 'https://groups.google.com/my-groups';
  }, [groupEmail]);

  const saEmailsText = useMemo(
    () => selectedSas.map((s) => s.email).filter(Boolean).join('\n'),
    [selectedSas]
  );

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
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '读取域名群组失败'));
    } finally {
      setLoadingOrgGroups(false);
    }
  };

  const runPoolCleanup = async (dryRun: boolean) => {
    if (!pool) return;
    const anyStage =
      revokeDrive ||
      removeOrgMembers ||
      deleteOrgGroup ||
      deleteGcpSas ||
      deleteLocalSas ||
      deletePool;
    if (!anyStage) {
      notify('error', '请至少勾选 1 个清理阶段');
      return;
    }
    if (revokeDrive) {
      if (!driveAdminId) {
        notify('error', '阶段 1（共享盘收回）请选择共享盘管理员账号');
        return;
      }
      if (selectedDriveIds.length === 0) {
        notify('error', '阶段 1（共享盘收回）请至少勾选 1 个目标共享盘');
        return;
      }
    }
    if ((removeOrgMembers || deleteOrgGroup) && !isFreeGroupEmailInput) {
      if (!orgGroupAdminId || !groupEmail.trim()) {
        notify('error', '阶段 2（域名群组清理）请选择角色 C 管理员并填写群组邮箱');
        return;
      }
    }
    if (deleteGcpSas && !gcpAccountId) {
      notify('error', '阶段 3（GCP 云端 SA 清理）请选择角色 A（GCP 建号账号）');
      return;
    }
    if (!dryRun && (!report || !report.dry_run || report.total_matched === 0)) {
      notify('error', '请先执行 Dry-Run 预览并核对匹配清单');
      return;
    }

    setBusy(dryRun ? 'preview' : 'execute');
    try {
      const res = await api.cleanupSaProvision({
        dry_run: dryRun,
        pool_id: pool.id,
        revoke_drive_permissions: revokeDrive,
        drive_admin_account_id: revokeDrive ? driveAdminId : '',
        drive_ids: revokeDrive ? selectedDriveIds : [],
        group_email: groupEmail.trim(),
        remove_from_org_group: !isFreeGroupEmailInput && removeOrgMembers,
        delete_org_group: !isFreeGroupEmailInput && deleteOrgGroup,
        org_group_account_id:
          !isFreeGroupEmailInput && (removeOrgMembers || deleteOrgGroup)
            ? orgGroupAdminId
            : '',
        delete_gcp_sas: deleteGcpSas,
        gcp_account_id: deleteGcpSas ? gcpAccountId : '',
        delete_local_sas: deleteLocalSas,
        delete_pool: deletePool,
      });
      setReport(res);
      window.setTimeout(() => {
        resultRef.current?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
      }, 60);
      if (dryRun) {
        notify('info', `Dry-Run 预览完成：共匹配 ${res.total_matched} 项待清理（尚未改动任何数据）`);
      } else {
        await onCleaned();
        notify(
          res.errors.length === 0 ? 'success' : 'info',
          res.errors.length === 0
            ? `清理完成：共执行 ${res.total_executed} / ${res.total_matched} 项`
            : `清理结束：已执行 ${res.total_executed} 项，含 ${res.errors.length} 条告警或错误`
        );
        if (res.pool_deleted) {
          onPoolDeleted?.();
        }
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清理执行失败'));
    } finally {
      setBusy('');
    }
  };

  const buildDirectReq = (dryRun: boolean) => ({
    dry_run: dryRun,
    pool_id: '',
    account_ids: selectedSas.map((s) => s.id),
    revoke_drive_permissions: revokeDrive,
    drive_admin_account_id: driveAdminId,
    drive_ids: selectedDriveIds,
    group_email: groupEmail.trim(),
    remove_from_org_group: removeOrgMembers,
    delete_org_group: false, // locked OFF in individual SA mode
    org_group_account_id: orgGroupAdminId,
    delete_gcp_sas: deleteGcpSas,
    gcp_account_id: gcpAccountId,
    delete_local_sas: deleteLocalSas,
    delete_pool: false, // locked OFF in individual SA mode
  });

  const handlePreview = async () => {
    if (isPoolMode) {
      await runPoolCleanup(true);
      return;
    }
    setBusy('preview');
    try {
      const rep = await api.cleanupSaProvision(buildDirectReq(true));
      setReport(rep);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '清理预览失败'));
    } finally {
      setBusy('');
    }
  };

  const handleExecute = async () => {
    if (isPoolMode) {
      await runPoolCleanup(false);
      return;
    }
    if (
      !(await confirmDialog({
        title: '执行 SA 联动清理',
        message: `确认对所选 ${selectedSas.length} 个 SA 执行联动清理？\n（仅清理所选 SA，绝不会移除整个群组或删除号池本身）`,
        confirmLabel: '确认清理',
      }))
    ) {
      return;
    }
    setBusy('execute');
    try {
      const rep = await api.cleanupSaProvision(buildDirectReq(false));
      setReport(rep);
      notify(
        'success',
        `联动清理完成：收回共享盘 ${rep.drive_revoked}、移出群组 ${rep.org_group_members_removed}、删 GCP SA ${rep.gcp_sas_deleted}、删本地 SA ${rep.local_sas_deleted}`
      );
      await onCleaned();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '执行联动清理失败'));
    } finally {
      setBusy('');
    }
  };

  const content = isPoolMode ? (
    <div className="space-y-3">
      <div className="text-xs text-ink-muted">
        按共享盘、域名群组、GCP 云端 SA、本地记录顺序清理；需先执行 Dry-Run 预览核对清单，不删个人管理员或 GCP 项目。
      </div>

      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '阶段 1 · 收回共享盘权限（直加 SA、域名群组与免费群组）',
            badge: 'Drive API · 免人机',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              setReport(null);
            },
            children: revokeDrive ? (
              <div className="space-y-2.5">
                <FormRow label="共享盘管理员 (角色 B)" required>
                  <FieldSelect
                    value={driveAdminId}
                    onChange={(e) => {
                      setDriveAdminId(e.target.value);
                      setReport(null);
                    }}
                    className={selectCls}
                  >
                    <option value="">-- 请选择共享盘管理员 OAuth 账号 --</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </FieldSelect>
                </FormRow>
                <FormRow label="目标共享盘" group>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                    {sharedDrives.map((d) => {
                      const checked = selectedDriveIds.includes(d.drive_id);
                      return (
                        <label
                          key={d.drive_id}
                          className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={() => {
                              setReport(null);
                              setSelectedDriveIds((prev) =>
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
                    <FieldSelect
                      value={orgGroupAdminId}
                      onChange={(e) => {
                        setOrgGroupAdminId(e.target.value);
                        setOrgGroups([]);
                        setReport(null);
                      }}
                      className={selectCls}
                    >
                      <option value="">-- 可选：域名群组管理员账号（角色 C）--</option>
                      {oauthAccounts.map((a) => (
                        <option key={a.id} value={a.id}>
                          {a.name} ({a.email})
                        </option>
                      ))}
                    </FieldSelect>
                    <button
                      type="button"
                      disabled={loadingOrgGroups || !orgGroupAdminId}
                      onClick={() => void handleLoadOrgGroups(orgGroupAdminId)}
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
                    <FieldInput
                      value={groupEmail}
                      onChange={(e) => {
                        setGroupEmail(e.target.value);
                        setReport(null);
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
                              setGroupEmail(g.email);
                              setReport(null);
                            }}
                            className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                              groupEmail.trim().toLowerCase() === g.email.toLowerCase()
                                ? 'border-blue-500 bg-slate-100 text-blue-700 dark:bg-zinc-800 dark:text-blue-300'
                                : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-slate-300'
                            }`}
                          >
                            {g.email}
                            {g.direct_members_count != null ? ` (${g.direct_members_count}人)` : ''}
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
                        checked={removeOrgMembers}
                        onChange={(e) => {
                          setRemoveOrgMembers(e.target.checked);
                          setReport(null);
                        }}
                      />
                      从该域名群组移出本号池 SA 成员（保留群组本身与人类群主）
                    </label>
                    <label className="inline-flex items-center gap-2 cursor-pointer text-red-700 dark:text-red-400">
                      <input
                        type="checkbox"
                        checked={deleteOrgGroup}
                        onChange={(e) => {
                          setDeleteOrgGroup(e.target.checked);
                          setReport(null);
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
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              setReport(null);
            },
            children: deleteGcpSas ? (
              <div className="space-y-2">
                <div className="text-[11px] text-ink-muted">
                  云端 SA 删除后本地私钥立即失效，建议同时勾选阶段 4 清理本地记录。
                </div>
                <FormRow label="GCP 建号账号 (角色 A)" required>
                  <FieldSelect
                    value={gcpAccountId}
                    onChange={(e) => {
                      setGcpAccountId(e.target.value);
                      setReport(null);
                    }}
                    className={selectCls}
                  >
                    <option value="">-- 请选择带 cloud-platform 权限的账号 --</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </FieldSelect>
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
                    checked={deleteLocalSas}
                    onChange={(e) => {
                      setDeleteLocalSas(e.target.checked);
                      setReport(null);
                    }}
                  />
                  删除 StrmFlow 本地 SA 记录（自动跳过被其他号池或网盘主账号引用的 SA）
                </label>
                <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
                  <input
                    type="checkbox"
                    checked={deletePool}
                    onChange={(e) => {
                      setDeletePool(e.target.checked);
                      setReport(null);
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
          disabled={Boolean(busy)}
          onClick={() => void handlePreview()}
          className={btnSecondaryCls}
        >
          {busy === 'preview' ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : null}
          {busy === 'preview'
            ? `正在 Dry-Run 预览 (${elapsedSec}s)...`
            : '步骤 1 · Dry-Run 预览全部待清理项'}
        </button>
        {report && !report.dry_run && report.errors.length === 0 ? (
          <span className="inline-flex items-center gap-1.5 h-7 rounded-md border border-emerald-300 dark:border-emerald-700 bg-emerald-50 dark:bg-emerald-950/50 px-3 text-xs font-semibold text-emerald-700 dark:text-emerald-300">
            <CheckCircle2 className="h-3.5 w-3.5" />
            本次清理已执行完毕 ({report.total_executed}/{report.total_matched})
          </span>
        ) : (
          <button
            type="button"
            disabled={
              Boolean(busy) || !report || !report.dry_run || report.total_matched === 0
            }
            onClick={async () => {
              if (!report || !pool) return;
              const parts: string[] = [];
              if (report.drive_matched > 0)
                parts.push(`收回共享盘权限 ${report.drive_matched} 条`);
              if (report.org_group_members_matched > 0)
                parts.push(`域名群组移出 SA ${report.org_group_members_matched} 个`);
              if (report.org_group_will_delete)
                parts.push(`永久删除域名群组 ${report.org_group_email}`);
              if (report.gcp_sas_matched > 0)
                parts.push(`删除 GCP 云端 SA ${report.gcp_sas_matched} 个`);
              if (report.local_sas_matched > 0)
                parts.push(`删除本地 SA 记录 ${report.local_sas_matched} 个`);
              if (report.pool_will_delete) parts.push(`删除号池「${pool.name}」`);
              if (
                !(await confirmDialog({
                  title: '执行号池清理',
                  message: `确认执行以下清理操作？\n\n• ${parts.join('\n• ')}\n\n已核对 Dry-Run 清单后点击确定继续。`,
                  confirmLabel: '确认清理',
                }))
              ) {
                return;
              }
              void handleExecute();
            }}
            className={btnDangerCls}
          >
            {busy === 'execute' ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <ShieldOff className="h-3.5 w-3.5" />
            )}
            {busy === 'execute'
              ? `正在执行云端清理 (${elapsedSec}s)...`
              : `步骤 2 · 确认执行清理 (${report?.dry_run ? report.total_matched : 0})`}
          </button>
        )}
      </div>

      {busy && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
              <Loader2 className="h-4 w-4 animate-spin shrink-0 text-blue-600 dark:text-blue-400" />
              <span>
                {busy === 'execute'
                  ? '正在执行全链路云端与本地清理，请勿关闭窗口…'
                  : '正在扫描云端与本地待清理清单（只读 Dry-Run）…'}
              </span>
            </div>
            <span className="font-mono text-xs font-semibold text-slate-600 dark:text-zinc-300 whitespace-nowrap">
              已耗时 {elapsedSec}s
            </span>
          </div>
          <div className="text-[11px] text-ink-muted">
            {activeJob?.phase
              ? `当前进度：${activeJob.phase}`
              : busy === 'execute'
                ? '正在按顺序调用 Google Drive / 域名群组 / GCP IAM 接口逐项清理（通常耗时 20–60 秒）…'
                : '正在查询共享盘权限、域名群组成员与 GCP 云端 SA 状态…'}
          </div>
          {activeJob && typeof activeJob.total === 'number' && activeJob.total > 0 ? (
            <div className="space-y-1">
              <div className="h-2 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
                <div
                  className="h-full rounded-full bg-blue-600 dark:bg-blue-400 transition-all duration-300"
                  style={{
                    width: `${Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))}%`,
                  }}
                />
              </div>
              <div className="flex justify-between font-mono text-[10px] text-ink-muted">
                <span>
                  已完成 {activeJob.processed} / {activeJob.total}
                </span>
                <span>
                  {Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))}%
                </span>
              </div>
            </div>
          ) : (
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
              <div className="h-full w-1/3 rounded-full bg-blue-500 animate-pulse" />
            </div>
          )}
        </div>
      )}

      {report && <PoolCleanupDetailedReport report={report} resultRef={resultRef} />}
    </div>
  ) : (
    <div className="space-y-3 text-xs">
      {/* 目标 SA 摘要 */}
      <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-1.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="font-semibold text-slate-800 dark:text-zinc-100">
            待清理目标：{selectedSas.length} 个 Service Account
            {affectedPools.length > 0 && (
              <span className="ml-2 font-normal text-ink-muted">
                （将同步从号池「{affectedPools.map((p) => p.name).join('、')}」自动移出）
              </span>
            )}
          </div>
          {saEmailsText && <CopyButton text={saEmailsText} label="复制邮箱清单" />}
        </div>
        <div className="flex flex-wrap gap-1.5 max-h-20 overflow-y-auto">
          {selectedSas.map((sa) => (
            <span
              key={sa.id}
              className="rounded border border-indigo-200/70 dark:border-indigo-900/60 bg-white dark:bg-zinc-900 px-2 py-0.5 font-mono text-[11px] text-slate-700 dark:text-zinc-300"
            >
              {sa.name}
            </span>
          ))}
        </div>
      </div>

      {/* 4 阶段配置 */}
      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '阶段 1 · 收回共享盘直加权限',
            description: '仅收回所选 SA 的个人直加记录，不会把任何群组踢出共享盘。',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              setReport(null);
            },
            children: revokeDrive ? (
              <div className="space-y-2">
                <select
                  value={driveAdminId}
                  onChange={(e) => {
                    setDriveAdminId(e.target.value);
                    setReport(null);
                  }}
                  className={`${selectCls} lg:h-8 text-xs`}
                >
                  <option value="">-- 选择共享盘管理员 --</option>
                  {oauthAccounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name} ({a.email}){a.read_only_lock ? ' [只读锁]' : ''}
                    </option>
                  ))}
                </select>
                <div className="flex flex-wrap gap-1.5">
                  {sharedDrives.map((d) => {
                    const checked = selectedDriveIds.includes(d.drive_id);
                    return (
                      <label
                        key={d.drive_id}
                        className="inline-flex items-center gap-1 rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[11px] cursor-pointer"
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={(e) => {
                            setSelectedDriveIds(
                              e.target.checked
                                ? [...selectedDriveIds, d.drive_id]
                                : selectedDriveIds.filter((x) => x !== d.drive_id)
                            );
                            setReport(null);
                          }}
                        />
                        {d.drive_name}
                      </label>
                    );
                  })}
                </div>
              </div>
            ) : undefined,
          },
          {
            id: 'stage-2',
            title: '阶段 2 · 从群组移出所选 SA',
            description:
              '域名组织群组支持 API 自动移出；免费 @googlegroups.com 群组提供直达管理页手动勾选移除。',
            checked: removeOrgMembers,
            onToggle: (checked) => {
              setRemoveOrgMembers(checked);
              setReport(null);
            },
            children: removeOrgMembers ? (
              <div className="space-y-2">
                <input
                  value={groupEmail}
                  onChange={(e) => {
                    setGroupEmail(e.target.value);
                    setReport(null);
                  }}
                  placeholder="目标群组邮箱（域名群或 xxx@googlegroups.com）"
                  className={`${inputCls} lg:h-8 text-xs font-mono`}
                />
                {freeGroups.length > 0 && (
                  <div className="flex flex-wrap gap-1">
                    {freeGroups.map((g) => (
                      <button
                        key={g.email}
                        type="button"
                        onClick={() => {
                          setGroupEmail(g.email);
                          setReport(null);
                        }}
                        className="rounded border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 px-2 py-0.5 text-[10.5px] text-slate-600 dark:text-zinc-300 hover:border-blue-400"
                      >
                        {g.email}
                      </button>
                    ))}
                  </div>
                )}
                {groupEmail && !isFreeGroupEmailInput && (
                  <select
                    value={orgGroupAdminId}
                    onChange={(e) => {
                      setOrgGroupAdminId(e.target.value);
                      setReport(null);
                    }}
                    className={`${selectCls} lg:h-8 text-xs`}
                  >
                    <option value="">-- 选择域名群组管理员 --</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email})
                      </option>
                    ))}
                  </select>
                )}
              </div>
            ) : undefined,
          },
          {
            id: 'stage-3',
            title: '阶段 3 · 删除 GCP 云端 SA（保留项目）',
            description: `仅永久删除所选的 ${selectedSas.length} 个云端 Service Account，不影响 GCP 项目与其他 SA。`,
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              setReport(null);
            },
            children: deleteGcpSas ? (
              <select
                value={gcpAccountId}
                onChange={(e) => {
                  setGcpAccountId(e.target.value);
                  setReport(null);
                }}
                className={`${selectCls} lg:h-8 text-xs`}
              >
                <option value="">-- 选择带 cloud-platform 权限的 GCP 建号账号 --</option>
                {oauthAccounts.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.name} ({a.email})
                  </option>
                ))}
              </select>
            ) : undefined,
          },
          {
            id: 'stage-4',
            title: '阶段 4 · 删除本地 SA 并自动移出所有所属号池',
            description:
              '同步删除本地凭证、角色缓存，并自动从所属号池移出避免悬空残留；仍自动保护网盘主账号/Watch 监听账号，且不删号池本身。',
            checked: deleteLocalSas,
            onToggle: (checked) => {
              setDeleteLocalSas(checked);
              setReport(null);
            },
          },
        ]}
      />

      {/* 实时执行进度条 */}
      {busy === 'execute' && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3 space-y-1.5">
          <div className="flex items-center justify-between text-slate-800 dark:text-zinc-100">
            <span className="inline-flex items-center gap-1.5 font-medium">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400" />
              {activeJob?.phase || '正在执行 SA 联动清理流...'}
            </span>
            {activeJob && activeJob.total && activeJob.total > 0 && (
              <span className="font-mono text-[11px] tabular-nums text-slate-600 dark:text-zinc-300">
                {activeJob.processed} / {activeJob.total}
              </span>
            )}
          </div>
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800">
            <div
              className="h-full bg-blue-600 transition-all"
              style={{
                width:
                  activeJob && activeJob.total && activeJob.total > 0
                    ? `${Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))}%`
                    : '45%',
              }}
            />
          </div>
        </div>
      )}

      {/* 预览 / 执行结果报告 */}
      {report && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2 font-semibold text-slate-800 dark:text-zinc-100">
            <span className="inline-flex items-center gap-1.5">
              {report.dry_run ? (
                <ShieldAlert className="h-4 w-4 text-amber-600 dark:text-amber-400" />
              ) : (
                <CheckCircle2 className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
              )}
              {report.dry_run ? '干跑预览结果（尚未改动任何云端或本地数据）' : '联动清理已执行完成'}
            </span>
            <span className="font-mono text-[11px] text-ink-muted">
              耗时 {report.duration_ms} ms
            </span>
          </div>

          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[11px]">
            <div className="rounded bg-white dark:bg-zinc-900 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
              共享盘直加：
              <b>
                {report.dry_run
                  ? report.drive_matched
                  : `${report.drive_revoked}/${report.drive_matched}`}
              </b>
            </div>
            <div className="rounded bg-white dark:bg-zinc-900 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
              域名群成员：
              <b>
                {report.dry_run
                  ? report.org_group_members_matched
                  : `${report.org_group_members_removed}/${report.org_group_members_matched}`}
              </b>
            </div>
            <div className="rounded bg-white dark:bg-zinc-900 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
              GCP 云端 SA：
              <b>
                {report.dry_run
                  ? report.gcp_sas_matched
                  : `${report.gcp_sas_deleted}/${report.gcp_sas_matched}`}
              </b>
            </div>
            <div className="rounded bg-white dark:bg-zinc-900 px-2.5 py-1.5 border border-slate-200/70 dark:border-zinc-800">
              本地 SA + 号池移出：
              <b>
                {report.dry_run
                  ? report.local_sas_matched
                  : `${report.local_sas_deleted}/${report.local_sas_matched}`}
              </b>
            </div>
          </div>

          {report.is_free_google_group && report.free_group_manage_url && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-2.5 py-2 text-[11px] text-slate-700 dark:text-zinc-300">
              <span>
                免费群组 <b>{report.org_group_email}</b> 需在 Google Groups 网页手动移出所选 SA（已自动保留群组本身不动）：
              </span>
              <a
                href={report.free_group_manage_url}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1 rounded bg-blue-600 px-2 py-1 text-white hover:bg-blue-700"
              >
                <ExternalLink className="h-3.5 w-3.5" /> 打开该群成员页
              </a>
            </div>
          )}

          <CleanupStepRows steps={report.steps} errors={report.errors} />
        </div>
      )}
    </div>
  );

  if (renderLayout) {
    return <>{renderLayout({ content, busy, report, handlePreview, handleExecute })}</>;
  }
  return content;
}

function PoolCleanupDetailedReport({
  report,
  resultRef,
}: {
  report: SaCleanupReport;
  resultRef: React.RefObject<HTMLDivElement>;
}) {
  const isDone = !report.dry_run;
  const allCleanOk = isDone && report.errors.length === 0;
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
      ref={resultRef}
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
            {report.dry_run
              ? `预览结果：共匹配 ${report.total_matched} 项待清理（尚未改动任何云端或本地数据）`
              : `全链路清理完成！共执行 ${report.total_executed} / ${report.total_matched} 项 · 耗时 ${(report.duration_ms / 1000).toFixed(1)}s`}
          </span>
        </div>
      </div>

      <div className="flex flex-wrap gap-2 text-[11px]">
        <span className={summaryBadgeCls}>
          共享盘收回{' '}
          {report.dry_run ? report.drive_matched : `${report.drive_revoked}/${report.drive_matched}`}
        </span>
        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
          <span>
            群组移出{' '}
            {report.dry_run
              ? report.org_group_members_matched
              : `${report.org_group_members_removed}/${report.org_group_members_matched}`}
          </span>
          {report.org_group_will_delete &&
            (report.dry_run ? (
              <span>+ 删群</span>
            ) : report.org_group_deleted ? (
              <span className="inline-flex items-center gap-0.5">
                + 已删群 <Check className="h-3.5 w-3.5 shrink-0" />
              </span>
            ) : (
              <span>+ 删群失败</span>
            ))}
        </span>
        <span className={summaryBadgeCls}>
          GCP SA{' '}
          {report.dry_run
            ? report.gcp_sas_matched
            : `${report.gcp_sas_deleted}/${report.gcp_sas_matched}`}
        </span>
        <span className={`${summaryBadgeCls} inline-flex items-center gap-1`}>
          <span>
            本地 SA{' '}
            {report.dry_run
              ? report.local_sas_matched
              : `${report.local_sas_deleted}/${report.local_sas_matched}`}
          </span>
          {report.pool_will_delete &&
            (report.dry_run ? (
              <span>+ 删池</span>
            ) : report.pool_deleted ? (
              <span className="inline-flex items-center gap-0.5">
                + 已删池 <Check className="h-3.5 w-3.5 shrink-0" />
              </span>
            ) : null)}
        </span>
      </div>

      {isDone &&
        report.gcp_sas_deleted > 0 &&
        report.local_sas_deleted === 0 &&
        !report.pool_deleted && (
          <div className="rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400 leading-relaxed">
            云端 SA 已删除，本地记录尚未清理；可勾选上方阶段 4 继续清理，或在号池删除弹窗中同步清理本地 SA。
          </div>
        )}

      {report.unbound_drives.length > 0 && (
        <div className="text-[11px] text-amber-700 dark:text-amber-300">
          删池后将自动解绑网盘（仅清除号池绑定，不影响网盘本身）：
          {report.unbound_drives.join('、')}
        </div>
      )}

      {report.drive_items.length > 0 && (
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
              {report.drive_items.map((it, i) => (
                <tr
                  key={`${it.drive_id}-${it.permission_id}-${i}`}
                  className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
                >
                  <td className={`${cleanupTdCls} whitespace-nowrap font-medium`}>
                    {it.drive_name}
                  </td>
                  <td className={`${cleanupTdCls} whitespace-nowrap text-ink-muted`}>
                    {it.perm_type}
                  </td>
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

      {report.org_group_members.length > 0 && (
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
              {report.org_group_members.map((m, i) => (
                <tr
                  key={`${m.member_email}-${i}`}
                  className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
                >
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

      {report.gcp_sas.length > 0 && (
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
              {report.gcp_sas.map((g, i) => (
                <tr
                  key={`${g.project_id}-${g.sa_email}-${i}`}
                  className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
                >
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
                      <span className="inline-flex items-center whitespace-nowrap rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-ink-muted">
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

      {report.local_sas.length > 0 && (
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
              {report.local_sas.map((ls) => (
                <tr
                  key={ls.account_id}
                  className="hover:bg-slate-50/80 dark:hover:bg-zinc-900/60"
                >
                  <td className={`${cleanupTdCls} whitespace-nowrap`}>{ls.name}</td>
                  <td className={`${cleanupTdCls} font-mono text-[11px] break-all`}>{ls.email}</td>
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

      <CleanupStepRows steps={report.steps} errors={report.errors} />
    </div>
  );
}
