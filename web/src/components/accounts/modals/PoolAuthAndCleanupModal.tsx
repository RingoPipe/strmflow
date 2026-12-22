import { useId, useMemo, useState } from 'react';
import { Check, KeyRound, Loader2, X } from 'lucide-react';
import { accountsApi } from '../../../api/accounts';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import type {
  AccountPool,
  GoogleAccount,
  SaProvisionAuthMode,
  SaProvisionRunReport,
} from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import { Modal } from '../../ui/Modal';
import { TabPanel, UnderlineTabs } from '../../ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';
import { CopySaEmailsBox } from '../CopySaEmailsBox';
import {
  SaAuthModeConfigurator,
  type SaAuthFormValue,
  type SaDriveRoleOption,
} from '../SaAuthModeConfigurator';
import { SaCleanupFlow } from '../SaCleanupFlow';
import {
  filterOAuthAccounts,
  filterOrgGroupAccounts,
  filterSharedDrives,
  findDefaultDriveAdminAccount,
} from '../accountFilters';
import { getErrorMessage } from '../../../utils/error';

export function PoolAuthAndCleanupModal({
  open = true,
  pool,
  initialTab = 'grant',
  accounts,
  drives,
  activeJobs = [],
  onClose,
}: {
  open?: boolean;
  pool: AccountPool;
  initialTab?: 'grant' | 'cleanup';
  accounts: GoogleAccount[];
  drives: DriveRecord[];
  activeJobs?: ActiveJob[];
  onClose: () => void;
}) {
  const oauthAccounts = useMemo(() => filterOAuthAccounts(accounts), [accounts]);
  const defaultOrgAccId = useMemo(() => filterOrgGroupAccounts(accounts)[0]?.id || '', [accounts]);
  const defaultDriveAdminId = useMemo(
    () => findDefaultDriveAdminAccount(accounts)?.id || '',
    [accounts]
  );
  const teamDrives = useMemo(() => filterSharedDrives(drives, true), [drives]);
  const initialDriveIds = useMemo(() => {
    const bound = teamDrives.filter((d) => d.pool_id === pool.id).map((d) => d.drive_id);
    return bound.length > 0 ? bound : teamDrives.map((d) => d.drive_id);
  }, [teamDrives, pool.id]);

  const [tab, setTab] = useState<'grant' | 'cleanup'>(initialTab);
  const [authMode, setAuthMode] = useState<SaProvisionAuthMode>(() =>
    defaultOrgAccId ? 'org_group' : 'direct_sa'
  );
  const [authOrgAccId, setAuthOrgAccId] = useState(defaultOrgAccId);
  const [authGroupEmail, setAuthGroupEmail] = useState('');
  const [authDriveAdminId, setAuthDriveAdminId] = useState(defaultDriveAdminId);
  const [authDriveRole, setAuthDriveRole] = useState<SaDriveRoleOption>('reader');
  const [authDriveIds, setAuthDriveIds] = useState<string[]>(initialDriveIds);
  const [grantBusy, setGrantBusy] = useState(false);
  const [cleanupBusy, setCleanupBusy] = useState(false);
  const [authRunReport, setAuthRunReport] = useState<SaProvisionRunReport | null>(null);
  const [grantSubmitError, setGrantSubmitError] = useState('');
  const grantFieldErrors = useFieldErrors<
    'orgGroupAccountId' | 'groupEmail' | 'driveAdminAccountId' | 'selectedDriveIds'
  >();

  const busy = grantBusy || cleanupBusy;

  const handleRunPoolGrant = async () => {
    const ok = grantFieldErrors.validate(() => ({
      driveAdminAccountId:
        authMode === 'direct_sa' && !authDriveAdminId
          ? '直加 SA 模式请选择共享盘管理员 OAuth 账号'
          : undefined,
      selectedDriveIds:
        authMode === 'direct_sa' && authDriveIds.length === 0
          ? '请至少勾选 1 个目标共享盘'
          : undefined,
      orgGroupAccountId:
        authMode === 'org_group' && !authOrgAccId ? '请选择域名群组管理员 OAuth 账号' : undefined,
      groupEmail:
        authMode === 'org_group' && !authGroupEmail.trim() ? '请填写组织群组邮箱' : undefined,
    }));
    if (!ok) {
      if (authMode === 'direct_sa' && !authDriveAdminId) {
        notify('error', '直加 SA 模式请选择共享盘管理员 OAuth 账号');
      } else if (authMode === 'direct_sa' && authDriveIds.length === 0) {
        notify('error', '请至少勾选 1 个目标共享盘');
      } else if (authMode === 'org_group' && (!authOrgAccId || !authGroupEmail.trim())) {
        notify('error', '域名组织群组模式请选择域名群组管理员并填写群组邮箱');
      }
      return;
    }
    setGrantSubmitError('');
    setGrantBusy(true);
    setAuthRunReport(null);
    try {
      const res = await accountsApi.runSaProvision({
        generate_sas: false,
        pool_id: pool.id,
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
      await refreshAccountsDomain();
      notify(
        res.errors.length === 0 ? 'success' : 'info',
        res.errors.length === 0
          ? '号池授权操作完成，并已自动刷新权限缓存'
          : `操作结束，含 ${res.errors.length} 条告警或错误`
      );
    } catch (e: unknown) {
      const msg = getErrorMessage(e);
      setGrantSubmitError(msg);
      notify('error', msg);
    } finally {
      setGrantBusy(false);
    }
  };

  const tabsPrefix = useId();

  return (
    <Modal
      open={open}
      title={`号池授权与清理 · ${pool.name}`}
      widthCls="max-w-5xl"
      heightCls="sm:sf-modal-h-640"
      error={tab === 'grant' && grantSubmitError ? grantSubmitError : undefined}
      subheader={
        <UnderlineTabs
          ariaLabel="号池授权与清理视图"
          idPrefix={tabsPrefix}
          active={tab}
          onChange={(next) => {
            if (!busy) setTab(next);
          }}
          tabs={[
            { key: 'grant', label: '批量授权（3 模式）' },
            { key: 'cleanup', label: '安全清理（授权 / 群组 / SA / 本地）' },
          ]}
        />
      }
      onClose={() => !busy && onClose()}
      footer={
        <button type="button" disabled={busy} onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <div className="space-y-4">
        <TabPanel id={`${tabsPrefix}-panel-${tab}`} labelledBy={`${tabsPrefix}-tab-${tab}`}>
          {tab === 'grant' ? (
            <div className="space-y-3">
              <SaAuthModeConfigurator
                variant="pool_modal"
                oauthAccounts={oauthAccounts}
                teamDrives={teamDrives}
                value={{
                  authMode,
                  orgGroupAccountId: authOrgAccId,
                  groupEmail: authGroupEmail,
                  driveAdminAccountId: authDriveAdminId,
                  driveRole: authDriveRole,
                  selectedDriveIds: authDriveIds,
                }}
                onChange={(patch: Partial<SaAuthFormValue>) => {
                  if (patch.authMode !== undefined) {
                    setAuthMode(patch.authMode);
                    grantFieldErrors.clearAll();
                    setGrantSubmitError('');
                  }
                  if (patch.orgGroupAccountId !== undefined) {
                    setAuthOrgAccId(patch.orgGroupAccountId);
                    grantFieldErrors.clearField('orgGroupAccountId');
                  }
                  if (patch.groupEmail !== undefined) {
                    setAuthGroupEmail(patch.groupEmail);
                    grantFieldErrors.clearField('groupEmail');
                  }
                  if (patch.driveAdminAccountId !== undefined) {
                    setAuthDriveAdminId(patch.driveAdminAccountId);
                    grantFieldErrors.clearField('driveAdminAccountId');
                  }
                  if (patch.driveRole !== undefined) {
                    setAuthDriveRole(patch.driveRole);
                  }
                  if (patch.selectedDriveIds !== undefined) {
                    setAuthDriveIds(patch.selectedDriveIds);
                    grantFieldErrors.clearField('selectedDriveIds');
                  }
                }}
                fieldErrors={grantFieldErrors.errors}
              />

              <div className="flex justify-end pt-1">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleRunPoolGrant()}
                  className={btnPrimaryCls}
                >
                  {grantBusy ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <KeyRound className="h-3.5 w-3.5" />
                  )}
                  执行授权
                </button>
              </div>

              {authRunReport && (
                <div className="space-y-3 rounded-lg border border-border-default p-3 bg-surface-subtle/50 text-xs">
                  <div className="font-medium text-slate-800 dark:text-zinc-200">
                    执行结果：群组 +{authRunReport.group_members_added} · 网盘权限 +
                    {authRunReport.drive_perms_created} / 更新 {authRunReport.drive_perms_updated} /
                    跳过 {authRunReport.drive_perms_skipped} · 错误 {authRunReport.errors.length}
                  </div>
                  {authRunReport.target_sa_emails.length > 0 && authMode === 'free_group' && (
                    <CopySaEmailsBox
                      emails={authRunReport.target_sa_emails}
                      groupEmail={authRunReport.group_email || undefined}
                    />
                  )}
                  {authRunReport.steps.map((s, idx) => (
                    <div key={idx} className="flex items-start gap-1.5 text-[11px] text-ink-muted">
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
            <SaCleanupFlow
              targetMode="pool"
              pool={pool}
              accounts={accounts}
              drives={drives}
              activeJobs={activeJobs}
              onCleaned={refreshAccountsDomain}
              onPoolDeleted={onClose}
              onBusyChange={setCleanupBusy}
            />
          )}
        </TabPanel>
      </div>
    </Modal>
  );
}
