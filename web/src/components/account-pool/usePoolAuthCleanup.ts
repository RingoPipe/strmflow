import { useEffect, useMemo, useRef, useState } from 'react';
import type {
  AccountPool,
  ActiveJob,
  DriveRecord,
  GoogleAccount,
  OrgGroupBrief,
  SaCleanupReport,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../../types';
import { api } from '../../api';

export function usePoolAuthCleanup({
  accounts,
  drives,
  onRefreshAll,
  notify,
}: {
  accounts: GoogleAccount[];
  drives: DriveRecord[];
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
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


  return {
    authModalPool,
    setAuthModalPool,
    authModalTab,
    setAuthModalTab,
    authMode,
    setAuthMode,
    authOrgAccId,
    setAuthOrgAccId,
    authGcpAccId,
    setAuthGcpAccId,
    authGroupEmail,
    setAuthGroupEmail,
    authDriveAdminId,
    setAuthDriveAdminId,
    authDriveRole,
    setAuthDriveRole,
    authDriveIds,
    setAuthDriveIds,
    authBusy,
    authRunReport,
    setAuthRunReport,
    orgGroups,
    setOrgGroups,
    loadingOrgGroups,
    cleanRevokeDrive,
    setCleanRevokeDrive,
    cleanRemoveOrgMembers,
    setCleanRemoveOrgMembers,
    cleanDeleteOrgGroup,
    setCleanDeleteOrgGroup,
    cleanDeleteGcpSas,
    setCleanDeleteGcpSas,
    cleanDeleteLocalSas,
    setCleanDeleteLocalSas,
    cleanDeletePool,
    setCleanDeletePool,
    cleanupReport,
    setCleanupReport,
    cleanupRunMode,
    cleanupElapsedSec,
    cleanupLiveJob,
    cleanupResultRef,
    oauthAccounts,
    teamDrives,
    isFreeGroupEmailInput,
    freeGroupManageUrl,
    handleOpenAuthModal,
    handleLoadOrgGroups,
    handleRunPoolGrant,
    handleRunPoolCleanup,
  };
}
