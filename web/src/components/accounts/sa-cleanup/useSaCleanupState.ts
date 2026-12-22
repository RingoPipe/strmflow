import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { useAbortableRequest } from '../../../hooks/useAbortableRequest';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  OrgGroupBrief,
  SaCleanupReport,
} from '../../../types';
import { useConfirm } from '../../ui/confirmContext';
import {
  filterGcpCapableAccounts,
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterRwAdminAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from '../accountFilters';
import { useActiveJobPolling } from '../useActiveJobPolling';
import { getErrorMessage } from '../../../utils/error';
import { prefersReducedMotion } from '../../../utils/motion';

interface FreeGroupItem {
  email: string;
  drive_names: string[];
  source: string;
  manage_url: string;
}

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

export function useSaCleanupState({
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
}: SaCleanupFlowProps) {
  const confirmDialog = useConfirm();
  const isPoolMode = targetMode === 'pool';
  const notifyRef = useRef(notify);
  notifyRef.current = notify;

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
  const defaultOrgGroupAdminId = useMemo(() => orgGroupAccounts[0]?.id || '', [orgGroupAccounts]);
  const defaultGcpAccountId = useMemo(
    () =>
      isPoolMode ? gcpAccounts[0]?.id || '' : gcpAccounts[0]?.id || oauthAccounts[0]?.id || '',
    [isPoolMode, gcpAccounts, oauthAccounts]
  );
  const sharedDrives = useMemo(() => filterSharedDrives(drives, isPoolMode), [drives, isPoolMode]);

  const oauthAccountIdsKey = useMemo(
    () => oauthAccounts.map((a) => a.id).join('\0'),
    [oauthAccounts]
  );
  const sharedDriveIdsKey = useMemo(
    () => sharedDrives.map((d) => d.drive_id).join('\0'),
    [sharedDrives]
  );
  const selectedSaIdsKey = useMemo(() => selectedSas.map((s) => s.id).join('\0'), [selectedSas]);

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

  const [revokeDrive, setRevokeDriveState] = useState(true);
  const [driveAdminId, setDriveAdminIdState] = useState(defaultDriveAdminId);
  const [selectedDriveIds, setSelectedDriveIdsState] = useState<string[]>(initialDriveIds);
  const [removeOrgMembers, setRemoveOrgMembersState] = useState(false);
  const [deleteOrgGroup, setDeleteOrgGroupState] = useState(false);
  const [groupEmail, setGroupEmailState] = useState('');
  const [orgGroupAdminId, setOrgGroupAdminIdState] = useState(() => defaultOrgGroupAdminId);
  const orgGroupAdminIdRef = useRef(orgGroupAdminId);
  orgGroupAdminIdRef.current = orgGroupAdminId;
  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const {
    loading: loadingOrgGroups,
    run: runLoadOrgGroups,
    cancel: cancelLoadOrgGroups,
  } = useAbortableRequest();
  const [freeGroups, setFreeGroups] = useState<FreeGroupItem[]>([]);
  const [freeGroupsError, setFreeGroupsError] = useState<string | null>(null);
  const [deleteGcpSas, setDeleteGcpSasState] = useState(!isPoolMode);
  const [gcpAccountId, setGcpAccountIdState] = useState(() => defaultGcpAccountId);
  const [deleteLocalSas, setDeleteLocalSas] = useState(!isPoolMode);
  const [deletePool, setDeletePool] = useState(false);
  const fieldErrors = useFieldErrors<
    'driveAdminId' | 'selectedDriveIds' | 'orgGroupAdminId' | 'groupEmail' | 'gcpAccountId'
  >();

  const setRevokeDrive = (next: boolean) => {
    setRevokeDriveState(next);
    if (!next) {
      fieldErrors.clearField('driveAdminId');
      fieldErrors.clearField('selectedDriveIds');
    }
  };
  const setDriveAdminId = (next: React.SetStateAction<string>) => {
    setDriveAdminIdState(next);
    fieldErrors.clearField('driveAdminId');
  };
  const setSelectedDriveIds = (next: React.SetStateAction<string[]>) => {
    setSelectedDriveIdsState(next);
    fieldErrors.clearField('selectedDriveIds');
  };
  const setRemoveOrgMembers = (next: boolean) => {
    setRemoveOrgMembersState(next);
    if (!next && !deleteOrgGroup) {
      fieldErrors.clearField('orgGroupAdminId');
      fieldErrors.clearField('groupEmail');
    }
  };
  const setDeleteOrgGroup = (next: boolean) => {
    setDeleteOrgGroupState(next);
    if (!next && !removeOrgMembers) {
      fieldErrors.clearField('orgGroupAdminId');
      fieldErrors.clearField('groupEmail');
    }
  };
  const setGroupEmail = (next: string) => {
    setGroupEmailState(next);
    fieldErrors.clearField('groupEmail');
  };
  const setOrgGroupAdminId = (next: React.SetStateAction<string>) => {
    setOrgGroupAdminIdState(next);
    fieldErrors.clearField('orgGroupAdminId');
  };
  const setDeleteGcpSas = (next: boolean) => {
    setDeleteGcpSasState(next);
    if (!next) fieldErrors.clearField('gcpAccountId');
  };
  const setGcpAccountId = (next: React.SetStateAction<string>) => {
    setGcpAccountIdState(next);
    fieldErrors.clearField('gcpAccountId');
  };

  const [busy, setBusy] = useState<'' | 'preview' | 'execute'>('');
  const [report, setReport] = useState<SaCleanupReport | null>(null);
  const resultRef = useRef<HTMLDivElement | null>(null);
  const scrollTimerRef = useRef<number | null>(null);
  const prevOauthIdsKeyRef = useRef(oauthAccountIdsKey);
  const prevSharedDriveIdsKeyRef = useRef(sharedDriveIdsKey);
  const prevPoolIdRef = useRef(pool?.id);
  const prevSelectedSaIdsKeyRef = useRef(selectedSaIdsKey);

  // Reconcile account selections when the accounts prop changes
  useEffect(() => {
    const prevKey = prevOauthIdsKeyRef.current;
    prevOauthIdsKeyRef.current = oauthAccountIdsKey;
    const validIds = new Set(oauthAccountIdsKey ? oauthAccountIdsKey.split('\0') : []);
    const transitionedFromEmpty = prevKey === '' && oauthAccountIdsKey !== '';

    const currentOrgAdminId = orgGroupAdminIdRef.current;
    if (currentOrgAdminId && !validIds.has(currentOrgAdminId)) {
      cancelLoadOrgGroups();
      setOrgGroups([]);
    }

    setDriveAdminIdState((prev) => {
      if (prev) return validIds.has(prev) ? prev : defaultDriveAdminId;
      return transitionedFromEmpty ? defaultDriveAdminId : prev;
    });
    setOrgGroupAdminIdState((prev) => {
      if (prev) return validIds.has(prev) ? prev : defaultOrgGroupAdminId;
      return transitionedFromEmpty ? defaultOrgGroupAdminId : prev;
    });
    setGcpAccountIdState((prev) => {
      if (prev) return validIds.has(prev) ? prev : defaultGcpAccountId;
      return transitionedFromEmpty ? defaultGcpAccountId : prev;
    });
  }, [
    oauthAccountIdsKey,
    defaultDriveAdminId,
    defaultOrgGroupAdminId,
    defaultGcpAccountId,
    cancelLoadOrgGroups,
  ]);

  // Reconcile selected drives and report when pool, selected SAs, or drives change
  useEffect(() => {
    const poolChanged = isPoolMode && prevPoolIdRef.current !== pool?.id;
    const selectedSasChanged = !isPoolMode && prevSelectedSaIdsKeyRef.current !== selectedSaIdsKey;
    const prevDriveKey = prevSharedDriveIdsKeyRef.current;

    prevPoolIdRef.current = pool?.id;
    prevSelectedSaIdsKeyRef.current = selectedSaIdsKey;
    prevSharedDriveIdsKeyRef.current = sharedDriveIdsKey;

    if (poolChanged) {
      setSelectedDriveIdsState(initialDriveIds);
      setReport(null);
      return;
    }

    if (selectedSasChanged) {
      setReport(null);
    }

    const validDriveIds = new Set(sharedDriveIdsKey ? sharedDriveIdsKey.split('\0') : []);
    const transitionedFromEmpty = prevDriveKey === '' && sharedDriveIdsKey !== '';

    setSelectedDriveIdsState((prev) => {
      if (prev.length === 0) {
        return transitionedFromEmpty ? initialDriveIds : prev;
      }
      const next = prev.filter((id) => validDriveIds.has(id));
      if (next.length === 0) {
        return initialDriveIds;
      }
      if (next.length === prev.length) {
        return prev;
      }
      return next;
    });
  }, [isPoolMode, pool?.id, selectedSaIdsKey, sharedDriveIdsKey, initialDriveIds]);

  const clearScrollTimer = useCallback(() => {
    if (scrollTimerRef.current !== null) {
      window.clearTimeout(scrollTimerRef.current);
      scrollTimerRef.current = null;
    }
  }, []);

  useEffect(() => clearScrollTimer, [clearScrollTimer]);

  useEffect(() => {
    onBusyChange?.(Boolean(busy));
  }, [busy, onBusyChange]);

  useEffect(() => () => onBusyChange?.(false), [onBusyChange]);

  useEffect(() => {
    if (isPoolMode || !driveAdminId) {
      setFreeGroups([]);
      setFreeGroupsError(null);
      return;
    }
    let active = true;
    setFreeGroupsError(null);
    accountsApi
      .listFreeGroups(driveAdminId)
      .then((list) => {
        if (!active) return;
        setFreeGroups(list || []);
      })
      .catch((e: unknown) => {
        if (!active) return;
        const msg = getErrorMessage(e, '加载免费群组列表失败');
        setFreeGroups([]);
        setFreeGroupsError(msg);
        notifyRef.current('error', msg);
      });
    return () => {
      active = false;
    };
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
    () =>
      selectedSas
        .map((s) => s.email)
        .filter(Boolean)
        .join('\n'),
    [selectedSas]
  );

  const handleOrgGroupAdminChange = useCallback(
    (nextAdminId: string) => {
      cancelLoadOrgGroups();
      setOrgGroupAdminIdState(nextAdminId);
      fieldErrors.clearField('orgGroupAdminId');
      setOrgGroups([]);
      setReport(null);
    },
    [cancelLoadOrgGroups, fieldErrors]
  );

  const handleLoadOrgGroups = async (accId: string) => {
    if (!accId) {
      notify('error', '请先选择域名群组管理员账号');
      return;
    }
    await runLoadOrgGroups((signal) => accountsApi.listOrgGroups(accId, { signal }), {
      onSuccess: (list) => {
        setOrgGroups(list);
        if (list.length === 0) {
          notify('info', '该域名下暂未查询到现有群组（可在批量授权模式一中直接自动创建）');
        } else {
          notify('success', `已读取 ${list.length} 个域名群组`);
        }
      },
      onError: (e) => {
        notify('error', getErrorMessage(e, '读取域名群组失败'));
      },
    });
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
    const ok = fieldErrors.validate(() => ({
      driveAdminId: revokeDrive && !driveAdminId ? '共享盘收回：请选择共享盘管理员账号' : undefined,
      selectedDriveIds:
        revokeDrive && selectedDriveIds.length === 0
          ? '共享盘收回：请至少勾选 1 个目标共享盘'
          : undefined,
      orgGroupAdminId:
        (removeOrgMembers || deleteOrgGroup) && !isFreeGroupEmailInput && !orgGroupAdminId
          ? '请选择域名群组管理员账号'
          : undefined,
      groupEmail:
        (removeOrgMembers || deleteOrgGroup) && !isFreeGroupEmailInput && !groupEmail.trim()
          ? '请填写群组邮箱'
          : undefined,
      gcpAccountId:
        deleteGcpSas && !gcpAccountId ? 'GCP 云端 SA 清理：请选择 GCP 建号账号' : undefined,
    }));
    if (!ok) {
      if (revokeDrive && !driveAdminId) {
        notify('error', '共享盘收回：请选择共享盘管理员账号');
      } else if (revokeDrive && selectedDriveIds.length === 0) {
        notify('error', '共享盘收回：请至少勾选 1 个目标共享盘');
      } else if (
        (removeOrgMembers || deleteOrgGroup) &&
        !isFreeGroupEmailInput &&
        (!orgGroupAdminId || !groupEmail.trim())
      ) {
        notify('error', '域名群组清理：请选择域名群组管理员账号并填写群组邮箱');
      } else if (deleteGcpSas && !gcpAccountId) {
        notify('error', 'GCP 云端 SA 清理：请选择 GCP 建号账号');
      }
      return;
    }
    if (!dryRun && (!report || !report.dry_run || report.total_matched === 0)) {
      notify('error', '请先执行 Dry-Run 预览并核对匹配清单');
      return;
    }

    setBusy(dryRun ? 'preview' : 'execute');
    try {
      const res = await accountsApi.cleanupSaProvision({
        dry_run: dryRun,
        pool_id: pool.id,
        revoke_drive_permissions: revokeDrive,
        drive_admin_account_id: revokeDrive ? driveAdminId : '',
        drive_ids: revokeDrive ? selectedDriveIds : [],
        group_email: groupEmail.trim(),
        remove_from_org_group: !isFreeGroupEmailInput && removeOrgMembers,
        delete_org_group: !isFreeGroupEmailInput && deleteOrgGroup,
        org_group_account_id:
          !isFreeGroupEmailInput && (removeOrgMembers || deleteOrgGroup) ? orgGroupAdminId : '',
        delete_gcp_sas: deleteGcpSas,
        gcp_account_id: deleteGcpSas ? gcpAccountId : '',
        delete_local_sas: deleteLocalSas,
        delete_pool: deletePool,
      });
      setReport(res);
      clearScrollTimer();
      scrollTimerRef.current = window.setTimeout(() => {
        scrollTimerRef.current = null;
        if (typeof resultRef.current?.scrollIntoView === 'function') {
          resultRef.current.scrollIntoView({
            behavior: prefersReducedMotion() ? 'auto' : 'smooth',
            block: 'nearest',
          });
        }
      }, 60);
      if (dryRun) {
        notify(
          'info',
          `Dry-Run 预览完成：共匹配 ${res.total_matched} 项待清理（尚未改动任何数据）`
        );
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
      const rep = await accountsApi.cleanupSaProvision(buildDirectReq(true));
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
        message: `确认对所选 ${selectedSas.length} 个 SA 执行联动清理？\n仅清理所选 SA，不会移除整个群组或删除号池。`,
        confirmLabel: '确认清理',
      }))
    ) {
      return;
    }
    setBusy('execute');
    try {
      const rep = await accountsApi.cleanupSaProvision(buildDirectReq(false));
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

  const handleConfirmPoolExecute = async () => {
    if (!report || !pool) return;
    const parts: string[] = [];
    if (report.drive_matched > 0) parts.push(`收回共享盘权限 ${report.drive_matched} 条`);
    if (report.org_group_members_matched > 0)
      parts.push(`域名群组移出 SA ${report.org_group_members_matched} 个`);
    if (report.org_group_will_delete) parts.push(`永久删除域名群组 ${report.org_group_email}`);
    if (report.gcp_sas_matched > 0) parts.push(`删除 GCP 云端 SA ${report.gcp_sas_matched} 个`);
    if (report.local_sas_matched > 0) parts.push(`删除本地 SA 记录 ${report.local_sas_matched} 个`);
    if (report.pool_will_delete) parts.push(`删除号池「${pool.name}」`);
    if (
      !(await confirmDialog({
        title: '执行号池清理',
        message: `确认执行号池清理操作？\n将依次执行：${parts.join('、')}。`,
        confirmLabel: '确认清理',
      }))
    ) {
      return;
    }
    await handleExecute();
  };

  return {
    isPoolMode,
    pool,
    selectedSas,
    oauthAccounts,
    sharedDrives,
    affectedPools,
    revokeDrive,
    setRevokeDrive,
    driveAdminId,
    setDriveAdminId,
    selectedDriveIds,
    setSelectedDriveIds,
    removeOrgMembers,
    setRemoveOrgMembers,
    deleteOrgGroup,
    setDeleteOrgGroup,
    groupEmail,
    setGroupEmail,
    orgGroupAdminId,
    setOrgGroupAdminId,
    handleOrgGroupAdminChange,
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    freeGroups,
    freeGroupsError,
    deleteGcpSas,
    setDeleteGcpSas,
    gcpAccountId,
    setGcpAccountId,
    deleteLocalSas,
    setDeleteLocalSas,
    deletePool,
    setDeletePool,
    busy,
    report,
    setReport,
    resultRef,
    activeJob,
    elapsedSec,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    saEmailsText,
    fieldErrors: fieldErrors.errors,
    handleLoadOrgGroups,
    handlePreview,
    handleExecute,
    handleConfirmPoolExecute,
  };
}

export type SaCleanupController = ReturnType<typeof useSaCleanupState>;
