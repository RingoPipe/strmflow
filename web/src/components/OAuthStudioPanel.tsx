import { useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  ShieldOff,
  Trash2,
  X,
} from 'lucide-react';
import type {
  AccountDriveRole,
  AccountDriveRoleUpdateItem,
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  GoogleAuthType,
  OAuthAppDraft,
} from '../types';
import { api } from '../api';
import { DirectSaCleanupModal, InvalidAccountAuditModal } from './AccountMaintenanceModals';
import { AccountPoolTab, HealthBadge, ServiceAccountImportTab } from './AccountPoolTab';
import { GcpApiEnableCard, SaAutoProvisionTab } from './SaAutoProvisionTab';
import {
  FieldInput,
  FieldSelect,
  FieldTextarea,
  CopyButton,
  FormRow,
  Modal,
  Panel,
  SecretInput,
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
  useConfirm,
} from './UiPrimitives';

type DriveScopeChoice = 'readonly' | 'readwrite' | 'none';

function parseAccountOAuthPerms(acc: GoogleAccount): {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
} {
  const raw = (acc.oauth_scopes || '').trim();
  const tokens = raw
    .split(/\s+/)
    .map((t) => t.toLowerCase())
    .filter(Boolean);
  let driveScope: DriveScopeChoice;
  if (tokens.includes('https://www.googleapis.com/auth/drive')) {
    driveScope = 'readwrite';
  } else if (tokens.includes('https://www.googleapis.com/auth/drive.readonly')) {
    driveScope = 'readonly';
  } else if (tokens.length === 0) {
    // Legacy OAuth accounts without stored oauth_scopes infer Drive mode from read_only_lock
    driveScope = acc.read_only_lock ? 'readonly' : 'readwrite';
  } else {
    driveScope = 'none';
  }
  const low = raw.toLowerCase();
  return {
    driveScope,
    gcpSaBuilder: low.includes('cloud-platform'),
    orgGroupAdmin:
      low.includes('admin.directory.group') || low.includes('cloud-identity.groups'),
  };
}

function buildCustomOAuthScopes(perms: {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
}): string[] {
  const scopes: string[] = [];
  if (perms.driveScope === 'readonly') {
    scopes.push('https://www.googleapis.com/auth/drive.readonly');
  } else if (perms.driveScope === 'readwrite') {
    scopes.push('https://www.googleapis.com/auth/drive');
  }
  if (perms.gcpSaBuilder) {
    scopes.push('https://www.googleapis.com/auth/cloud-platform');
  }
  if (perms.orgGroupAdmin) {
    scopes.push(
      'https://www.googleapis.com/auth/admin.directory.group',
      'https://www.googleapis.com/auth/apps.groups.settings',
      'https://www.googleapis.com/auth/cloud-identity.groups'
    );
  }
  return scopes;
}

function scopeModeToOAuthPerms(scopeMode: string): {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
} {
  switch (scopeMode) {
    case 'readwrite':
      return { driveScope: 'readwrite', gcpSaBuilder: false, orgGroupAdmin: false };
    case 'gcp_sa_builder':
      return { driveScope: 'none', gcpSaBuilder: true, orgGroupAdmin: false };
    case 'org_group_admin':
      return { driveScope: 'none', gcpSaBuilder: false, orgGroupAdmin: true };
    case 'full_admin_all':
      return { driveScope: 'readwrite', gcpSaBuilder: true, orgGroupAdmin: true };
    default:
      return { driveScope: 'readonly', gcpSaBuilder: false, orgGroupAdmin: false };
  }
}

function permsToScopeMode(perms: {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
}): OAuthAppDraft['scope_mode'] {
  if (perms.driveScope === 'readwrite') {
    return perms.gcpSaBuilder || perms.orgGroupAdmin ? 'full_admin_all' : 'readwrite';
  }
  if (perms.gcpSaBuilder) return 'gcp_sa_builder';
  if (perms.orgGroupAdmin) return 'org_group_admin';
  return 'readonly';
}

function formatDriveRoleBadge(role?: string): { label: string; cls: string } {
  switch ((role || '').trim()) {
    case 'manager':
    case 'organizer':
      return {
        label: '管理员',
        cls: 'bg-purple-50 text-purple-700 dark:bg-purple-950/60 dark:text-purple-300',
      };
    case 'content_manager':
    case 'fileOrganizer':
      return {
        label: '内容管理员',
        cls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
      };
    case 'contributor':
    case 'writer':
      return {
        label: '贡献者',
        cls: 'bg-cyan-50 text-cyan-700 dark:bg-cyan-950/60 dark:text-cyan-300',
      };
    case 'commenter':
      return {
        label: '评论者',
        cls: 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300',
      };
    case 'viewer':
    case 'reader':
      return {
        label: '查看者',
        cls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
      };
    case 'no_access':
      return {
        label: '无权限',
        cls: 'bg-red-50 text-red-600 dark:bg-red-950/50 dark:text-red-300',
      };
    case 'error':
      return {
        label: '探测异常',
        cls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300',
      };
    default:
      return {
        label: '未探测',
        cls: 'bg-slate-100 text-slate-500 dark:bg-zinc-800 dark:text-zinc-400',
      };
  }
}

export function OAuthStudioPanel({
  config,
  accounts,
  pools,
  accountHealth,
  accountDriveRoles = [],
  drives,
  onSaveConfig: _onSaveConfig,
  onRefreshAll,
  notify,
}: {
  config: AppConfig;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles?: AccountDriveRole[];
  drives: DriveRecord[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const [sectionTab, setSectionTab] = useState<'accounts' | 'pools' | 'auto_sa' | 'import_sa'>(
    'accounts'
  );
  const confirmDialog = useConfirm();
  const [showAddModal, setShowAddModal] = useState(false);
  const [addTab, setAddTab] = useState<'oauth' | 'rclone' | 'manual'>('oauth');
  const [showAuditModal, setShowAuditModal] = useState(false);
  const [selectedSaIds, setSelectedSaIds] = useState<string[]>([]);
  const [directCleanupSas, setDirectCleanupSas] = useState<GoogleAccount[] | null>(null);

  const oauthAccounts = useMemo(
    () => accounts.filter((a) => (a.auth_type || 'oauth') === 'oauth'),
    [accounts]
  );
  const saAccountsCount = useMemo(
    () => accounts.filter((a) => a.auth_type === 'service_account').length,
    [accounts]
  );

  const [accTypeFilter, setAccTypeFilter] = useState<'all' | 'oauth' | 'sa'>('all');
  const [accPoolFilter, setAccPoolFilter] = useState<string>('all');
  const [accSearch, setAccSearch] = useState('');
  const [accPage, setAccPage] = useState(1);
  const [accPageSize, setAccPageSize] = useState(15);

  const pooledAccountIdSet = useMemo(() => {
    const set = new Set<string>();
    pools.forEach((p) => p.account_ids.forEach((id) => set.add(id)));
    return set;
  }, [pools]);

  const filteredAccounts = useMemo(() => {
    const q = accSearch.trim().toLowerCase();
    const targetPool =
      accPoolFilter !== 'all' && accPoolFilter !== '__unpooled__'
        ? pools.find((p) => p.id === accPoolFilter)
        : null;
    const poolSet = targetPool ? new Set(targetPool.account_ids) : null;

    return accounts.filter((acc) => {
      const isSa = acc.auth_type === 'service_account';
      if (accTypeFilter === 'oauth' && isSa) return false;
      if (accTypeFilter === 'sa' && !isSa) return false;
      if (accPoolFilter === '__unpooled__' && pooledAccountIdSet.has(acc.id)) return false;
      if (poolSet && !poolSet.has(acc.id)) return false;
      if (q) {
        const hay = `${acc.name || ''} ${acc.email || ''} ${acc.sa_project_id || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [accounts, accTypeFilter, accPoolFilter, accSearch, pools, pooledAccountIdSet]);

  const totalPages = Math.max(1, Math.ceil(filteredAccounts.length / accPageSize));
  const safeAccPage = Math.min(accPage, totalPages);
  const pagedAccounts = useMemo(() => {
    const start = (safeAccPage - 1) * accPageSize;
    return filteredAccounts.slice(start, start + accPageSize);
  }, [filteredAccounts, safeAccPage, accPageSize]);

  const liveSelectedSas = useMemo(() => {
    const set = new Set(selectedSaIds);
    return accounts.filter((a) => a.auth_type === 'service_account' && set.has(a.id));
  }, [accounts, selectedSaIds]);

  const pagedSaIds = useMemo(
    () => pagedAccounts.filter((a) => a.auth_type === 'service_account').map((a) => a.id),
    [pagedAccounts]
  );
  const allPagedSasChecked =
    pagedSaIds.length > 0 && pagedSaIds.every((id) => selectedSaIds.includes(id));

  const visiblePageNumbers = useMemo(() => {
    const items: (number | 'ellipsis')[] = [];
    if (totalPages <= 7) {
      for (let i = 1; i <= totalPages; i++) items.push(i);
      return items;
    }
    items.push(1);
    const left = Math.max(2, safeAccPage - 1);
    const right = Math.min(totalPages - 1, safeAccPage + 1);
    if (left > 2) items.push('ellipsis');
    for (let i = left; i <= right; i++) items.push(i);
    if (right < totalPages - 1) items.push('ellipsis');
    items.push(totalPages);
    return items;
  }, [totalPages, safeAccPage]);

  const healthMap = useMemo(() => {
    const m = new Map<string, AccountHealthSnapshot>();
    accountHealth.forEach((h) => m.set(h.account_id, h));
    return m;
  }, [accountHealth]);

  const sharedDrives = useMemo(() => drives.filter((d) => d.is_team_drive), [drives]);
  const rwAdminAccounts = useMemo(
    () => oauthAccounts.filter((a) => a.enabled !== false && !a.read_only_lock),
    [oauthAccounts]
  );
  const driveRoleMap = useMemo(() => {
    const m = new Map<string, AccountDriveRole>();
    accountDriveRoles.forEach((r) => m.set(`${r.account_id}::${r.drive_id}`, r));
    return m;
  }, [accountDriveRoles]);

  const [draft, setDraft] = useState<OAuthAppDraft>(() => ({
    account_remark: config.oauth_draft?.account_remark || 'Google 账号',
    reuse_account_id: config.oauth_draft?.reuse_account_id || '',
    client_id: config.oauth_draft?.client_id || '',
    client_secret: config.oauth_draft?.client_secret || '',
    redirect_uri:
      config.oauth_draft?.redirect_uri || `${window.location.origin}/api/oauth/callback`,
    scope_mode: config.oauth_draft?.scope_mode || 'readonly',
  }));
  const [addPerms, setAddPerms] = useState<{
    driveScope: DriveScopeChoice;
    gcpSaBuilder: boolean;
    orgGroupAdmin: boolean;
  }>(() => scopeModeToOAuthPerms(config.oauth_draft?.scope_mode || 'readonly'));
  const [callbackUrlInput, setCallbackUrlInput] = useState('');

  const [rcloneConf, setRcloneConf] = useState('');
  const [rcloneReadonly, setRcloneReadonly] = useState(true);
  const [rcloneAutoDrives, setRcloneAutoDrives] = useState(true);

  const [manualAcc, setManualAcc] = useState({
    name: '',
    client_id: '',
    client_secret: '',
    refresh_token: '',
    read_only_lock: true,
  });

  const [busy, setBusy] = useState('');
  const [editingAcc, setEditingAcc] = useState<{
    id: string;
    name: string;
    email: string;
    auth_type: GoogleAuthType;
    client_id: string;
    client_secret: string;
    refresh_token: string;
    sa_private_key: string;
    qps_limit: string;
    enabled: boolean;
    read_only_lock: boolean;
    origDriveScope: DriveScopeChoice;
    origGcpSaBuilder: boolean;
    origOrgGroupAdmin: boolean;
    driveScope: DriveScopeChoice;
    gcpSaBuilder: boolean;
    orgGroupAdmin: boolean;
    reauthRedirectUri: string;
    reauthUrl: string;
    reauthCallbackInput: string;
    showAdvancedReauth: boolean;
    roleAdminId: string;
    roleSelectedDriveIds: string[];
    roleTarget: string;
    roleResults: AccountDriveRoleUpdateItem[];
  } | null>(null);
  const [discovered, setDiscovered] = useState<{
    accountId: string;
    email: string;
    shared_drives: { id: string; name: string }[];
  } | null>(null);

  const existingDriveIds = new Set(drives.map((d) => d.drive_id));

  const buildAddOAuthDraft = (): OAuthAppDraft => {
    const customScopes = buildCustomOAuthScopes(addPerms);
    return {
      ...draft,
      scope_mode: permsToScopeMode(addPerms),
      custom_scopes: customScopes,
    };
  };

  const handleOpenOAuth = async () => {
    const customScopes = buildCustomOAuthScopes(addPerms);
    if (customScopes.length === 0) {
      notify('error', '请至少选择一项 OAuth 授权权限');
      return;
    }
    setBusy('oauth');
    try {
      const res = await api.generateOAuthUrl(buildAddOAuthDraft());
      window.open(res.url, '_blank', 'noopener,noreferrer');
      notify('info', '已打开 Google 授权窗口');
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const handleExchangeCode = async () => {
    if (!callbackUrlInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('exchange');
    try {
      const acc = await api.exchangeOAuthCode(callbackUrlInput.trim(), buildAddOAuthDraft());
      setCallbackUrlInput('');
      setShowAddModal(false);
      notify('success', `已绑定账号 ${acc.email || acc.name}`);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const handleImportRclone = async () => {
    if (!rcloneConf.trim()) {
      notify('error', '请粘贴 rclone.conf 内容');
      return;
    }
    setBusy('rclone');
    try {
      const res = await api.importRcloneConf(rcloneConf, rcloneReadonly, rcloneAutoDrives);
      setRcloneConf('');
      setShowAddModal(false);
      notify('success', `导入账号 ${res.accounts_added} 个，共享盘 ${res.drives_added} 个`);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const handleSaveManual = async () => {
    if (
      !manualAcc.name.trim() ||
      !manualAcc.client_id.trim() ||
      !manualAcc.client_secret.trim() ||
      !manualAcc.refresh_token.trim()
    ) {
      notify('error', '请填写完整字段');
      return;
    }
    setBusy('manual');
    try {
      await api.saveAccount(manualAcc);
      setShowAddModal(false);
      notify('success', '账号已保存');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const editPermsChanged = Boolean(
    editingAcc &&
      editingAcc.auth_type === 'oauth' &&
      (editingAcc.driveScope !== editingAcc.origDriveScope ||
        editingAcc.gcpSaBuilder !== editingAcc.origGcpSaBuilder ||
        editingAcc.orgGroupAdmin !== editingAcc.origOrgGroupAdmin)
  );

  const buildEditReauthDraft = (acc: NonNullable<typeof editingAcc>): OAuthAppDraft => {
    const customScopes = buildCustomOAuthScopes({
      driveScope: acc.driveScope,
      gcpSaBuilder: acc.gcpSaBuilder,
      orgGroupAdmin: acc.orgGroupAdmin,
    });
    const scopeMode: OAuthAppDraft['scope_mode'] =
      acc.driveScope === 'readwrite'
        ? acc.gcpSaBuilder || acc.orgGroupAdmin
          ? 'full_admin_all'
          : 'readwrite'
        : acc.gcpSaBuilder
        ? 'gcp_sa_builder'
        : acc.orgGroupAdmin
        ? 'org_group_admin'
        : 'readonly';
    return {
      account_remark: acc.name.trim(),
      target_account_id: acc.id,
      reuse_account_id: acc.id,
      client_id: acc.client_id.trim(),
      client_secret: acc.client_secret.trim(),
      redirect_uri:
        acc.reauthRedirectUri.trim() || `${window.location.origin}/api/oauth/callback`,
      scope_mode: scopeMode,
      custom_scopes: customScopes,
    };
  };

  const handleSaveEdit = async () => {
    if (!editingAcc) return;
    if (!editingAcc.name.trim()) {
      notify('error', '请填写账号备注名称');
      return;
    }
    setBusy('edit');
    try {
      const qps = editingAcc.qps_limit.trim() ? Number(editingAcc.qps_limit.trim()) : null;
      await api.saveAccount({
        id: editingAcc.id,
        name: editingAcc.name,
        auth_type: editingAcc.auth_type,
        client_id: editingAcc.client_id,
        client_secret: editingAcc.client_secret,
        refresh_token: editingAcc.refresh_token,
        sa_private_key: editingAcc.sa_private_key,
        qps_limit: qps && qps > 0 ? qps : null,
        enabled: editingAcc.enabled,
        read_only_lock: editingAcc.read_only_lock,
      });
      setEditingAcc(null);
      notify('success', '账号凭证已更新');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  const handleSaveAndGenerateReauth = async () => {
    if (!editingAcc || editingAcc.auth_type !== 'oauth') return;
    if (!editingAcc.name.trim()) {
      notify('error', '请填写账号备注名称');
      return;
    }
    const scopes = buildCustomOAuthScopes({
      driveScope: editingAcc.driveScope,
      gcpSaBuilder: editingAcc.gcpSaBuilder,
      orgGroupAdmin: editingAcc.orgGroupAdmin,
    });
    if (scopes.length === 0) {
      notify('error', '请至少保留一项 OAuth 授权权限');
      return;
    }
    setBusy('edit_reauth');
    try {
      const qps = editingAcc.qps_limit.trim() ? Number(editingAcc.qps_limit.trim()) : null;
      await api.saveAccount({
        id: editingAcc.id,
        name: editingAcc.name,
        auth_type: editingAcc.auth_type,
        client_id: editingAcc.client_id,
        client_secret: editingAcc.client_secret,
        refresh_token: editingAcc.refresh_token,
        sa_private_key: editingAcc.sa_private_key,
        qps_limit: qps && qps > 0 ? qps : null,
        enabled: editingAcc.enabled,
        read_only_lock: editingAcc.read_only_lock,
      });
      const res = await api.generateOAuthUrl(buildEditReauthDraft(editingAcc));
      setEditingAcc((prev) => (prev ? { ...prev, reauthUrl: res.url } : prev));
      notify('success', '已保存基础设置并生成重新授权链接，请点击下方链接完成 Google 授权');
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '生成重新授权链接失败');
    } finally {
      setBusy('');
    }
  };

  const handleManualReauthExchange = async () => {
    if (!editingAcc) return;
    if (!editingAcc.reauthCallbackInput.trim()) {
      notify('error', '请粘贴回调 URL 或授权码');
      return;
    }
    setBusy('edit_exchange');
    try {
      const updated = await api.exchangeOAuthCode(
        editingAcc.reauthCallbackInput.trim(),
        buildEditReauthDraft(editingAcc)
      );
      setEditingAcc(null);
      notify('success', `已原位更新账号「${updated.name}」的授权权限与令牌`);
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '回调换取令牌失败');
    } finally {
      setBusy('');
    }
  };

  const handleApplyDriveRoles = async () => {
    if (!editingAcc) return;
    if (!editingAcc.roleAdminId) {
      notify('error', '请先选择具备共享盘管理权限的管理员账号');
      return;
    }
    if (editingAcc.roleSelectedDriveIds.length === 0) {
      notify('error', '请至少勾选一个目标共享盘');
      return;
    }
    setBusy('edit_drive_roles');
    try {
      const res = await api.updateAccountDriveRoles(
        editingAcc.id,
        editingAcc.roleAdminId,
        editingAcc.roleSelectedDriveIds,
        editingAcc.roleTarget
      );
      setEditingAcc((prev) => (prev ? { ...prev, roleResults: res.results || [] } : prev));
      const okCnt = (res.results || []).filter((r) => r.ok).length;
      const totalCnt = (res.results || []).length;
      if (okCnt === totalCnt) {
        notify('success', `已完成 ${okCnt}/${totalCnt} 个共享盘的云端角色调整并刷新缓存`);
      } else {
        notify('info', `共享盘角色调整完成：成功 ${okCnt}/${totalCnt}，详见下方逐盘结果`);
      }
      await onRefreshAll();
    } catch (e: any) {
      notify('error', e.message || '调整共享盘角色失败');
    } finally {
      setBusy('');
    }
  };

  const handleScanDrives = async (accId: string) => {
    setBusy(accId);
    try {
      const res = await api.discoverDrives(accId);
      setDiscovered({ accountId: accId, email: res.email, shared_drives: res.shared_drives });
    } catch (e: any) {
      notify('error', e.message);
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="space-y-4">
      <UnderlineTabs
        active={sectionTab}
        onChange={setSectionTab}
        tabs={[
          { key: 'accounts', label: '账号列表', count: accounts.length },
          { key: 'pools', label: '号池与调度', count: pools.length },
          { key: 'auto_sa', label: '全自动 SA 向导' },
          { key: 'import_sa', label: '批量导入 SA' },
        ]}
      />

      {sectionTab === 'pools' && (
        <AccountPoolTab
          accounts={accounts}
          pools={pools}
          healthList={accountHealth}
          driveRoles={accountDriveRoles}
          drives={drives}
          onRefreshAll={onRefreshAll}
          notify={notify}
        />
      )}

      {sectionTab === 'auto_sa' && (
        <SaAutoProvisionTab
          accounts={accounts}
          pools={pools}
          drives={drives}
          onOpenAddOAuth={(scopeMode) => {
            const defaultRemark =
              scopeMode === 'gcp_sa_builder'
                ? 'GCP SA 建号账号'
                : scopeMode === 'org_group_admin'
                ? '域名群组管理员'
                : scopeMode === 'readwrite'
                ? '共享盘管理员账号'
                : 'Google 账号';
            setDraft((prev) => ({
              ...prev,
              account_remark: defaultRemark,
              scope_mode: scopeMode,
              reuse_account_id: prev.reuse_account_id || oauthAccounts[0]?.id || '',
            }));
            setAddPerms(scopeModeToOAuthPerms(scopeMode));
            setAddTab('oauth');
            setShowAddModal(true);
          }}
          onRefreshAll={onRefreshAll}
          notify={notify}
        />
      )}

      {sectionTab === 'import_sa' && (
        <ServiceAccountImportTab
          pools={pools}
          onImported={async () => {
            await onRefreshAll();
            setSectionTab('pools');
          }}
          notify={notify}
        />
      )}

      {sectionTab === 'accounts' && (
        <>
          <Toolbar
            left={
              <span className="text-xs text-slate-500 dark:text-zinc-400">
                已绑定 <b>{accounts.length}</b> 个 Google 授权凭证（支持 OAuth 与 Service Account 混编号池）
              </span>
            }
            right={
              <div className="inline-flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={accounts.length === 0}
                  onClick={() => setShowAuditModal(true)}
                  className={btnSecondaryCls}
                  title="并发实测全部账号令牌状态，识别失效/空壳账号并安全清理"
                >
                  <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 检测无效账号
                </button>
                <button
                  type="button"
                  onClick={() => setShowAddModal(true)}
                  className={btnPrimaryCls}
                >
                  <Plus className="h-3.5 w-3.5" /> 添加 OAuth 账号
                </button>
              </div>
            }
          />

          <Panel noPad>
            {/* 筛选与搜索栏 */}
            <div className="flex flex-wrap items-center justify-between gap-2.5 border-b border-slate-100 dark:border-zinc-800 px-4 py-2.5 bg-slate-50/50 dark:bg-zinc-900/40">
              <div className="flex flex-wrap items-center gap-2">
                <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs">
                  {(
                    [
                      { key: 'all', label: '全部', count: accounts.length },
                      { key: 'oauth', label: 'OAuth', count: oauthAccounts.length },
                      { key: 'sa', label: 'SA', count: saAccountsCount },
                    ] as const
                  ).map((item) => {
                    const active = accTypeFilter === item.key;
                    return (
                      <button
                        key={item.key}
                        type="button"
                        onClick={() => {
                          setAccTypeFilter(item.key);
                          setAccPage(1);
                        }}
                        className={`inline-flex items-center justify-center gap-1 rounded-md px-2.5 py-2.5 lg:py-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 font-medium transition-colors ${
                          active
                            ? 'bg-blue-600 text-white shadow-xs'
                            : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                        }`}
                      >
                        <span>{item.label}</span>
                        <span
                          className={`tabular-nums text-[11px] ${
                            active ? 'text-blue-100' : 'text-slate-400 dark:text-zinc-500'
                          }`}
                        >
                          {item.count}
                        </span>
                      </button>
                    );
                  })}
                </div>

                {pools.length > 0 && (
                  <select
                    value={accPoolFilter}
                    onChange={(e) => {
                      setAccPoolFilter(e.target.value);
                      setAccPage(1);
                    }}
                    className="h-11 lg:h-8 max-w-[220px] shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
                    aria-label="按号池筛选"
                  >
                    <option value="all">全部号池归属</option>
                    {pools.map((p) => (
                      <option key={p.id} value={p.id}>
                        号池：{p.name} ({p.account_ids.length})
                      </option>
                    ))}
                    <option value="__unpooled__">未入池账号</option>
                  </select>
                )}
              </div>

              <div className="relative flex-1 min-w-[190px] max-w-xs">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-slate-400" />
                <input
                  type="text"
                  aria-label="搜索备注、邮箱或 GCP 项目"
                  value={accSearch}
                  onChange={(e) => {
                    setAccSearch(e.target.value);
                    setAccPage(1);
                  }}
                  placeholder="搜索备注 / 邮箱 / GCP 项目..."
                  className={`${inputCls} lg:h-8 pl-8 ${accSearch ? 'pr-11 lg:pr-7' : 'pr-3'} py-1 text-xs`}
                />
                {accSearch && (
                  <button
                    type="button"
                    aria-label="清空搜索"
                    onClick={() => {
                      setAccSearch('');
                      setAccPage(1);
                    }}
                    title="清空搜索"
                    className="absolute right-0 lg:right-2 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 text-slate-400 hover:text-slate-600 dark:hover:text-zinc-200"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            </div>

            {/* SA 多选联动清理条 */}
            {liveSelectedSas.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-200 dark:border-zinc-800 bg-slate-50/80 dark:bg-zinc-900/70 px-4 py-2 text-xs">
                <span className="text-slate-700 dark:text-zinc-200">
                  已勾选 <b>{liveSelectedSas.length}</b> 个 SA，可直接发起联动清理（共享盘 / 群组 / 云端 SA / 本地记录）
                </span>
                <div className="inline-flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setDirectCleanupSas(liveSelectedSas)}
                    className="inline-flex h-7 items-center gap-1 rounded-md bg-red-600 hover:bg-red-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
                  >
                    <Trash2 className="h-3.5 w-3.5" /> 联动清理流 ({liveSelectedSas.length})
                  </button>
                  <button
                    type="button"
                    onClick={() => setSelectedSaIds([])}
                    className="h-7 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
                  >
                    清空选择
                  </button>
                </div>
              </div>
            )}

            <div className="overflow-x-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={`${tableThCls} w-9`}>
                      <input
                        type="checkbox"
                        disabled={pagedSaIds.length === 0}
                        checked={allPagedSasChecked}
                        title={
                          pagedSaIds.length > 0
                            ? '全选 / 取消本页 SA（用于联动清理流）'
                            : '本页无 SA 账号'
                        }
                        onChange={(e) => {
                          if (e.target.checked) {
                            setSelectedSaIds((prev) => Array.from(new Set([...prev, ...pagedSaIds])));
                          } else {
                            const drop = new Set(pagedSaIds);
                            setSelectedSaIds((prev) => prev.filter((id) => !drop.has(id)));
                          }
                        }}
                        className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500 disabled:opacity-30"
                      />
                    </th>
                    <th className={tableThCls}>备注名称</th>
                    <th className={tableThCls}>账号邮箱</th>
                    <th className={tableThCls}>权限 / QPS</th>
                    <th className={tableThCls}>调度状态</th>
                    <th className={`${tableThCls} text-right`}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredAccounts.length === 0 ? (
                    <tr>
                      <td colSpan={6} className="py-12 text-center text-xs text-slate-400">
                        {accounts.length === 0 ? (
                          '暂无授权账号，点击右上角「添加 OAuth 账号」或切到「批量导入 SA」导入凭证'
                        ) : (
                          <div className="flex flex-col items-center gap-2">
                            <span>没有符合当前筛选条件的账号</span>
                            <button
                              type="button"
                              onClick={() => {
                                setAccTypeFilter('all');
                                setAccPoolFilter('all');
                                setAccSearch('');
                                setAccPage(1);
                              }}
                              className={btnGhostCls}
                            >
                              重置筛选条件
                            </button>
                          </div>
                        )}
                      </td>
                    </tr>
                  ) : (
                    pagedAccounts.map((acc) => {
                      const isSa = acc.auth_type === 'service_account';
                      const h = healthMap.get(acc.id);
                      const needReset = h && (h.status === 'cooling' || h.status === 'dead');
                      const saChecked = isSa && selectedSaIds.includes(acc.id);
                      return (
                        <tr
                          key={acc.id}
                          className={`hover:bg-slate-50 dark:hover:bg-zinc-800/60 transition-colors ${
                            saChecked ? 'bg-indigo-50/40 dark:bg-indigo-950/20' : ''
                          }`}
                        >
                          <td className={tableTdCls}>
                            {isSa ? (
                              <input
                                type="checkbox"
                                checked={saChecked}
                                title="勾选此 SA 参与联动清理流"
                                onChange={(e) => {
                                  if (e.target.checked) {
                                    setSelectedSaIds((prev) =>
                                      prev.includes(acc.id) ? prev : [...prev, acc.id]
                                    );
                                  } else {
                                    setSelectedSaIds((prev) => prev.filter((id) => id !== acc.id));
                                  }
                                }}
                                className="rounded border-slate-300 text-indigo-600 focus:ring-indigo-500"
                              />
                            ) : (
                              <span className="text-[10px] text-slate-300 dark:text-zinc-700 select-none">
                                —
                              </span>
                            )}
                          </td>
                          <td className={`${tableTdCls} font-semibold whitespace-nowrap`}>
                            <div className="flex items-center gap-1.5">
                              <span>{acc.name}</span>
                              <span
                                className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                  isSa
                                    ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                    : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
                                }`}
                              >
                                {isSa ? 'SA' : 'OAuth'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                            <div>{acc.email || '-'}</div>
                            {isSa && acc.sa_project_id && (
                              <div className="text-[10px] text-slate-400">{acc.sa_project_id}</div>
                            )}
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span
                                className={`rounded px-2 py-0.5 text-xs font-medium ${
                                  acc.read_only_lock
                                    ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                                    : 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300'
                                }`}
                              >
                                {acc.read_only_lock ? '只读' : '读写'}
                              </span>
                              {!isSa && (acc.oauth_scopes || '').includes('cloud-platform') && (
                                <span className="rounded bg-indigo-50 dark:bg-indigo-950/60 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300">
                                  GCP建号
                                </span>
                              )}
                              {!isSa &&
                                ((acc.oauth_scopes || '').includes('admin.directory.group') ||
                                  (acc.oauth_scopes || '').includes('cloud-identity.groups')) && (
                                  <span className="rounded bg-purple-50 dark:bg-purple-950/60 px-1.5 py-0.5 text-[10px] font-medium text-purple-700 dark:text-purple-300">
                                    组织群组
                                  </span>
                                )}
                              <span className="font-mono text-[11px] text-slate-500">
                                {acc.qps_limit ? `${acc.qps_limit} QPS` : '全局 QPS'}
                              </span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <div className="inline-flex items-center gap-1.5">
                              <HealthBadge health={h} />
                              {needReset && (
                                <button
                                  type="button"
                                  title="重置冷却/异常状态"
                                  onClick={async () => {
                                    await api.resetAccountHealth(acc.id);
                                    notify('info', `已重置「${acc.name}」的调度状态`);
                                    await onRefreshAll();
                                  }}
                                  className="text-slate-400 hover:text-blue-600"
                                >
                                  <RotateCcw className="h-3.5 w-3.5" />
                                </button>
                              )}
                            </div>
                          </td>
                          <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                            <div className="inline-flex items-center gap-1.5">
                              <button
                                type="button"
                                disabled={busy === acc.id}
                                onClick={() => handleScanDrives(acc.id)}
                                className={btnGhostCls}
                              >
                                <Search className="h-3.5 w-3.5" />
                                {busy === acc.id ? '扫描中...' : '扫描共享盘'}
                              </button>
                              {!isSa &&
                                (() => {
                                  const personalDrive = drives.find(
                                    (d) => d.drive_id === 'root' && d.account_id === acc.id
                                  );
                                  return personalDrive ? (
                                    <button
                                      type="button"
                                      onClick={async () => {
                                        if (
                                          !(await confirmDialog({
                                            title: '移除个人盘',
                                            message: `确认取消添加个人盘「${personalDrive.drive_name}」？（将从网盘列表移除其本地索引）`,
                                            confirmLabel: '确认移除',
                                          }))
                                        ) {
                                          return;
                                        }
                                        try {
                                          await api.deleteDrive(personalDrive.drive_id);
                                          notify('info', '已取消添加个人云端硬盘');
                                          await onRefreshAll();
                                        } catch (e: any) {
                                          notify('error', e.message);
                                        }
                                      }}
                                      className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-7 rounded-md border border-emerald-200 dark:border-emerald-800/80 bg-emerald-50/70 dark:bg-emerald-950/40 px-2.5 text-xs font-medium text-emerald-700 dark:text-emerald-300 hover:border-red-300 hover:bg-red-50 hover:text-red-600 dark:hover:border-red-800 dark:hover:bg-red-950/50 dark:hover:text-red-300 transition-colors"
                                      title="点击取消添加个人云端硬盘"
                                    >
                                      移除个人盘
                                    </button>
                                  ) : (
                                    <button
                                      type="button"
                                      onClick={async () => {
                                        try {
                                          await api.saveDrive({
                                            drive_id: 'root',
                                            account_id: acc.id,
                                            drive_name:
                                              config.google.personal_drive_alias || '我的云端硬盘',
                                            is_team_drive: false,
                                          });
                                          notify('success', '已添加个人云端硬盘');
                                          await onRefreshAll();
                                        } catch (e: any) {
                                          notify('error', e.message);
                                        }
                                      }}
                                      className={btnGhostCls}
                                    >
                                      + 个人盘
                                    </button>
                                  );
                                })()}
                              <button
                                type="button"
                                onClick={() => {
                                  const perms = parseAccountOAuthPerms(acc);
                                  const defaultAdmin =
                                    rwAdminAccounts.find((a) => a.id !== acc.id)?.id ||
                                    rwAdminAccounts[0]?.id ||
                                    oauthAccounts.find((a) => a.id !== acc.id)?.id ||
                                    oauthAccounts[0]?.id ||
                                    '';
                                  setEditingAcc({
                                    id: acc.id,
                                    name: acc.name,
                                    email: acc.email || '',
                                    auth_type: acc.auth_type || 'oauth',
                                    client_id: '',
                                    client_secret: '',
                                    refresh_token: '',
                                    sa_private_key: '',
                                    qps_limit: acc.qps_limit ? String(acc.qps_limit) : '',
                                    enabled: acc.enabled !== false,
                                    read_only_lock: acc.read_only_lock,
                                    origDriveScope: perms.driveScope,
                                    origGcpSaBuilder: perms.gcpSaBuilder,
                                    origOrgGroupAdmin: perms.orgGroupAdmin,
                                    driveScope: perms.driveScope,
                                    gcpSaBuilder: perms.gcpSaBuilder,
                                    orgGroupAdmin: perms.orgGroupAdmin,
                                    reauthRedirectUri: `${window.location.origin}/api/oauth/callback`,
                                    reauthUrl: '',
                                    reauthCallbackInput: '',
                                    showAdvancedReauth: false,
                                    roleAdminId: defaultAdmin,
                                    roleSelectedDriveIds: [],
                                    roleTarget: 'reader',
                                    roleResults: [],
                                  });
                                }}
                                className={btnGhostCls}
                              >
                                <Pencil className="h-3.5 w-3.5" /> 编辑
                              </button>
                              {isSa && (
                                <button
                                  type="button"
                                  onClick={() => setDirectCleanupSas([acc])}
                                  className={btnGhostCls}
                                  title="无需建号池，直接联动清理此 SA 的共享盘权限 / 群组 / GCP 云端 / 号池与本地记录"
                                >
                                  <ShieldOff className="h-3.5 w-3.5 text-amber-600" /> 清理流
                                </button>
                              )}
                              <button
                                type="button"
                                aria-label={`删除账号 ${acc.name}`}
                                onClick={async () => {
                                  if (
                                    !(await confirmDialog({
                                      title: '删除本地账号',
                                      message: `确认仅删除本地账号「${acc.name}」？（将自动从所属号池移出，不删云端 SA）`,
                                      confirmLabel: '确认删除',
                                    }))
                                  )
                                    return;
                                  await api.deleteAccount(acc.id);
                                  notify('info', '账号已删除并从号池移出');
                                  await onRefreshAll();
                                }}
                                title="仅删除本地账号记录（自动移出所属号池）"
                                className={btnDangerCls}
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </div>
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>

            {/* 分页条 */}
            {filteredAccounts.length > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-100 dark:border-zinc-800 px-4 py-2.5 text-xs text-slate-500 dark:text-zinc-400 bg-slate-50/40 dark:bg-zinc-900/30">
                <div className="tabular-nums">
                  显示第{' '}
                  <b className="text-slate-700 dark:text-zinc-200">
                    {(safeAccPage - 1) * accPageSize + 1}
                  </b>
                  –
                  <b className="text-slate-700 dark:text-zinc-200">
                    {Math.min(safeAccPage * accPageSize, filteredAccounts.length)}
                  </b>{' '}
                  条，共{' '}
                  <b className="text-slate-700 dark:text-zinc-200">{filteredAccounts.length}</b> 条
                  {filteredAccounts.length !== accounts.length && (
                    <span className="ml-1 text-slate-400 dark:text-zinc-500">
                      （全部 {accounts.length} 条）
                    </span>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <select
                    value={accPageSize}
                    onChange={(e) => {
                      setAccPageSize(Number(e.target.value));
                      setAccPage(1);
                    }}
                    className="h-7 shrink-0 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-200 focus:border-blue-600 focus:outline-none"
                    aria-label="每页条数"
                  >
                    {[15, 30, 50, 100].map((n) => (
                      <option key={n} value={n}>
                        {n} 条 / 页
                      </option>
                    ))}
                  </select>

                  <div className="inline-flex items-center gap-1">
                    <button
                      type="button"
                      disabled={safeAccPage <= 1}
                      onClick={() => setAccPage((p) => Math.max(1, p - 1))}
                      className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
                      title="上一页"
                    >
                      <ChevronLeft className="h-3.5 w-3.5" />
                      上一页
                    </button>

                    {visiblePageNumbers.map((item, idx) =>
                      item === 'ellipsis' ? (
                        <span
                          key={`el-${idx}`}
                          className="px-1.5 text-slate-400 dark:text-zinc-500 select-none"
                        >
                          …
                        </span>
                      ) : (
                        <button
                          key={item}
                          type="button"
                          onClick={() => setAccPage(item)}
                          className={`h-7 min-w-[28px] rounded-md px-2 text-xs font-medium tabular-nums transition-colors ${
                            item === safeAccPage
                              ? 'bg-blue-600 text-white shadow-xs'
                              : 'border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
                          }`}
                        >
                          {item}
                        </button>
                      )
                    )}

                    <button
                      type="button"
                      disabled={safeAccPage >= totalPages}
                      onClick={() => setAccPage((p) => Math.min(totalPages, p + 1))}
                      className="inline-flex h-7 shrink-0 items-center justify-center gap-1 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors disabled:opacity-40 disabled:pointer-events-none"
                      title="下一页"
                    >
                      下一页
                      <ChevronRight className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              </div>
            )}
          </Panel>
        </>
      )}

      {/* 扫描到的共享盘选择弹窗 */}
      {discovered && (
        <Modal
          title={`可访问共享盘 - ${discovered.email} (${discovered.shared_drives.length})`}
          widthCls="max-w-2xl"
          onClose={() => setDiscovered(null)}
          footer={
            <button
              type="button"
              onClick={async () => {
                let added = 0;
                for (const sd of discovered.shared_drives) {
                  if (!existingDriveIds.has(sd.id)) {
                    await api.saveDrive({
                      drive_id: sd.id,
                      account_id: discovered.accountId,
                      drive_name: sd.name,
                      is_team_drive: true,
                    });
                    added++;
                  }
                }
                notify('success', `已批量添加 ${added} 个共享盘`);
                await onRefreshAll();
              }}
              className={btnPrimaryCls}
            >
              一键添加全部
            </button>
          }
        >
          <table className="w-full border-collapse">
            <thead>
              <tr>
                <th className={tableThCls}>共享盘名称</th>
                <th className={tableThCls}>Drive ID</th>
                <th className={`${tableThCls} text-right`}>状态</th>
              </tr>
            </thead>
            <tbody>
              {discovered.shared_drives.map((sd) => {
                const exists = existingDriveIds.has(sd.id);
                return (
                  <tr key={sd.id}>
                    <td className={tableTdCls}>{sd.name}</td>
                    <td className={`${tableTdCls} font-mono text-xs text-slate-500`}>{sd.id}</td>
                    <td className={`${tableTdCls} text-right`}>
                      {exists ? (
                        <div className="inline-flex items-center gap-2">
                          <span className="text-xs text-emerald-600">已添加</span>
                          <button
                            type="button"
                            onClick={async () => {
                              if (
                                !(await confirmDialog({
                                  title: '移除共享盘',
                                  message: `确认移除共享盘「${sd.name}」？`,
                                  confirmLabel: '确认移除',
                                }))
                              )
                                return;
                              try {
                                await api.deleteDrive(sd.id);
                                notify('info', `已移除共享盘「${sd.name}」`);
                                await onRefreshAll();
                              } catch (e: any) {
                                notify('error', e.message);
                              }
                            }}
                            className="text-xs text-slate-400 hover:text-red-600 dark:hover:text-red-400 transition-colors"
                          >
                            移除
                          </button>
                        </div>
                      ) : (
                        <button
                          type="button"
                          onClick={async () => {
                            await api.saveDrive({
                              drive_id: sd.id,
                              account_id: discovered.accountId,
                              drive_name: sd.name,
                              is_team_drive: true,
                            });
                            await onRefreshAll();
                          }}
                          className={btnSecondaryCls}
                        >
                          添加
                        </button>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </Modal>
      )}

      {/* 编辑已有账号弹窗 */}
      {editingAcc && (
        <Modal
          title={`编辑账号 - ${editingAcc.name}`}
          widthCls="max-w-2xl"
          onClose={() =>
            busy !== 'edit' &&
            busy !== 'edit_reauth' &&
            busy !== 'edit_exchange' &&
            busy !== 'edit_drive_roles' &&
            setEditingAcc(null)
          }
          footer={
            <>
              <button
                type="button"
                disabled={
                  busy === 'edit' ||
                  busy === 'edit_reauth' ||
                  busy === 'edit_exchange' ||
                  busy === 'edit_drive_roles'
                }
                onClick={() => setEditingAcc(null)}
                className={btnSecondaryCls}
              >
                {editingAcc.reauthUrl ? '关闭' : '取消'}
              </button>
              {editingAcc.auth_type === 'oauth' && !editPermsChanged && (
                <button
                  type="button"
                  disabled={
                    busy === 'edit' ||
                    busy === 'edit_reauth' ||
                    busy === 'edit_exchange' ||
                    busy === 'edit_drive_roles'
                  }
                  onClick={handleSaveAndGenerateReauth}
                  className={btnSecondaryCls}
                  title="沿用当前勾选权限生成 Google 重新授权链接（可用于刷新过期令牌）"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  {busy === 'edit_reauth' ? '生成中...' : '重新授权'}
                </button>
              )}
              {editingAcc.auth_type === 'oauth' && editPermsChanged ? (
                <button
                  type="button"
                  disabled={
                    busy === 'edit_reauth' ||
                    busy === 'edit_exchange' ||
                    busy === 'edit_drive_roles'
                  }
                  onClick={handleSaveAndGenerateReauth}
                  className={btnPrimaryCls}
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  {busy === 'edit_reauth' ? '生成授权链接...' : '保存并生成授权链接'}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={
                    busy === 'edit' ||
                    busy === 'edit_reauth' ||
                    busy === 'edit_exchange' ||
                    busy === 'edit_drive_roles'
                  }
                  onClick={handleSaveEdit}
                  className={btnPrimaryCls}
                >
                  {busy === 'edit' ? '保存中...' : '保存修改'}
                </button>
              )}
            </>
          }
        >
          <div className="space-y-1">
            <FormRow label="备注名称" required>
              <FieldInput
                value={editingAcc.name}
                onChange={(e) => setEditingAcc({ ...editingAcc, name: e.target.value })}
                className={inputCls}
              />
            </FormRow>
            {editingAcc.auth_type === 'service_account' ? (
              <FormRow label="替换 SA 私钥">
                <FieldTextarea
                  rows={4}
                  value={editingAcc.sa_private_key}
                  onChange={(e) => setEditingAcc({ ...editingAcc, sa_private_key: e.target.value })}
                  placeholder="留空保持原私钥不变"
                  className={`${textareaCls} font-mono text-xs`}
                />
              </FormRow>
            ) : (
              <>
                <FormRow label="Client ID">
                  <FieldInput
                    value={editingAcc.client_id}
                    onChange={(e) =>
                      setEditingAcc({ ...editingAcc, client_id: e.target.value, reauthUrl: '' })
                    }
                    placeholder="留空保持不变"
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormRow>
                <FormRow label="Client Secret">
                  <SecretInput
                    value={editingAcc.client_secret}
                    onChange={(v) =>
                      setEditingAcc({ ...editingAcc, client_secret: v, reauthUrl: '' })
                    }
                    placeholder="留空保持不变"
                  />
                </FormRow>
                <FormRow label="Refresh Token">
                  <SecretInput
                    value={editingAcc.refresh_token}
                    onChange={(v) => setEditingAcc({ ...editingAcc, refresh_token: v })}
                    placeholder="留空保持不变"
                  />
                </FormRow>
              </>
            )}
            <FormRow label="单号 QPS 上限" tip="留空则继承系统设置中的全局 Google QPS 上限">
              <FieldInput
                type="number"
                step="0.5"
                min="0.5"
                max="50"
                value={editingAcc.qps_limit}
                onChange={(e) => setEditingAcc({ ...editingAcc, qps_limit: e.target.value })}
                placeholder="留空继承全局默认"
                className={inputCls}
              />
            </FormRow>
            <FormRow label="账号启用">
              <div className="pt-1">
                <Switch
                  checked={editingAcc.enabled}
                  onChange={(v) => setEditingAcc({ ...editingAcc, enabled: v })}
                  label={editingAcc.enabled ? '参与号池与同步调度' : '已禁用（不参与调度）'}
                />
              </div>
            </FormRow>
            <FormRow
              label="只读保护"
              tip="开启后仅允许读取，禁止修改或删除网盘文件；关闭后需确保凭证本身具备读写权限"
            >
              <div className="pt-1">
                <Switch
                  checked={editingAcc.read_only_lock}
                  onChange={(v) => setEditingAcc({ ...editingAcc, read_only_lock: v })}
                  label={editingAcc.read_only_lock ? '仅只读' : '允许读写'}
                />
              </div>
            </FormRow>

            {/* OAuth 授权权限增删与原位重新授权 */}
            {editingAcc.auth_type === 'oauth' && (
              <div className="mt-3 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                      OAuth 授权权限范围
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      开启或关闭任意权限后，点击「保存并生成授权链接」即可通过 Google 重新授权原位生效（保留当前账号 ID 与网盘/号池绑定）
                    </div>
                  </div>
                  {editPermsChanged && (
                    <span className="rounded-full bg-amber-100 dark:bg-amber-950/70 px-2 py-0.5 text-[11px] font-medium text-amber-800 dark:text-amber-300">
                      权限已变更 · 需重新授权
                    </span>
                  )}
                </div>

                {/* Drive 权限三选一 */}
                <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                  <span className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                    Google Drive 访问
                  </span>
                  <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs">
                    {(
                      [
                        { key: 'readonly', label: '只读 (readonly)' },
                        { key: 'readwrite', label: '读写与共享盘管理' },
                        { key: 'none', label: '不申请 Drive' },
                      ] as const
                    ).map((opt) => {
                      const active = editingAcc.driveScope === opt.key;
                      return (
                        <button
                          key={opt.key}
                          type="button"
                          onClick={() =>
                            setEditingAcc({
                              ...editingAcc,
                              driveScope: opt.key,
                              read_only_lock: opt.key !== 'readwrite',
                              reauthUrl: '',
                            })
                          }
                          className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                            active
                              ? 'bg-blue-600 text-white shadow-xs'
                              : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                          }`}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                {/* GCP 建号开关 */}
                <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
                  <div>
                    <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                      GCP 自动建 SA 权限 <code className="text-[11px] text-slate-500">(cloud-platform)</code>
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      用于自动创建 GCP 项目、批量签发与清理 Service Account 私钥
                    </div>
                  </div>
                  <Switch
                    checked={editingAcc.gcpSaBuilder}
                    ariaLabel="GCP 自动建 SA 权限"
                    onChange={(v) =>
                      setEditingAcc({ ...editingAcc, gcpSaBuilder: v, reauthUrl: '' })
                    }
                  />
                </div>

                {/* 域名组织群组开关 */}
                <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
                  <div>
                    <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                      域名组织群组管理{' '}
                      <code className="text-[11px] text-slate-500">(Cloud Identity / Directory)</code>
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      仅 Cloud Identity / Workspace 域名管理员账号需要开启
                    </div>
                  </div>
                  <Switch
                    checked={editingAcc.orgGroupAdmin}
                    ariaLabel="域名组织群组管理"
                    onChange={(v) =>
                      setEditingAcc({ ...editingAcc, orgGroupAdmin: v, reauthUrl: '' })
                    }
                  />
                </div>

                {buildCustomOAuthScopes({
                  driveScope: editingAcc.driveScope,
                  gcpSaBuilder: editingAcc.gcpSaBuilder,
                  orgGroupAdmin: editingAcc.orgGroupAdmin,
                }).length === 0 && (
                  <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
                    请至少保留一项授权权限，否则无法生成有效的 Google OAuth 链接。
                  </div>
                )}

                {/* 已生成的重新授权链接卡片 */}
                {editingAcc.reauthUrl && (
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3 space-y-2.5">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                        重新授权链接已生成（完成后将自动原位更新当前账号）
                      </span>
                      <div className="inline-flex items-center gap-1.5">
                        <a
                          href={editingAcc.reauthUrl}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex h-7 items-center gap-1 rounded-md bg-blue-600 hover:bg-blue-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          打开 Google 授权页
                        </a>
                        <CopyButton text={editingAcc.reauthUrl} label="复制链接" />
                      </div>
                    </div>
                    <div className="truncate rounded bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 px-2 py-1 font-mono text-[11px] text-slate-600 dark:text-zinc-300">
                      {editingAcc.reauthUrl}
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      打开后确认选中 <b>{editingAcc.email || editingAcc.name}</b> 并同意权限；网页回调成功后页面会自动刷新生效。
                    </div>
                  </div>
                )}

                {/* 折叠：自定义回调地址 / 桌面端手动粘贴回调 URL */}
                <div className="border-t border-slate-200/70 dark:border-zinc-800 pt-2">
                  <button
                    type="button"
                    onClick={() =>
                      setEditingAcc({
                        ...editingAcc,
                        showAdvancedReauth: !editingAcc.showAdvancedReauth,
                      })
                    }
                    className="inline-flex items-center gap-1 text-[11px] font-medium text-slate-500 hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400"
                  >
                    {editingAcc.showAdvancedReauth ? (
                      <>
                        <ChevronDown className="h-3.5 w-3.5 shrink-0" />
                        <span>收起自定义回调 / 桌面端手动换取</span>
                      </>
                    ) : (
                      <>
                        <ChevronRight className="h-3.5 w-3.5 shrink-0" />
                        <span>桌面端 / rclone 客户端（localhost 回调）？展开手动回调设置</span>
                      </>
                    )}
                  </button>
                  {editingAcc.showAdvancedReauth && (
                    <div className="mt-2 space-y-2 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-2.5">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="text-[11px] text-slate-500 dark:text-zinc-400">
                          回调 URI：
                        </span>
                        <input
                          value={editingAcc.reauthRedirectUri}
                          onChange={(e) =>
                            setEditingAcc({
                              ...editingAcc,
                              reauthRedirectUri: e.target.value,
                              reauthUrl: '',
                            })
                          }
                          className={`${inputCls} h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
                        />
                        <button
                          type="button"
                          onClick={() =>
                            setEditingAcc({
                              ...editingAcc,
                              reauthRedirectUri: 'http://127.0.0.1:53682/',
                              reauthUrl: '',
                            })
                          }
                          className="h-7 rounded border border-slate-200 dark:border-zinc-700 px-2 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
                        >
                          rclone 本地回调
                        </button>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <input
                          value={editingAcc.reauthCallbackInput}
                          onChange={(e) =>
                            setEditingAcc({ ...editingAcc, reauthCallbackInput: e.target.value })
                          }
                          placeholder="如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=..."
                          className={`${inputCls} h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
                        />
                        <button
                          type="button"
                          disabled={busy === 'edit_exchange'}
                          onClick={handleManualReauthExchange}
                          className="h-7 rounded-md bg-slate-800 hover:bg-slate-900 dark:bg-zinc-700 dark:hover:bg-zinc-600 px-2.5 text-[11px] font-medium text-white disabled:opacity-50"
                        >
                          {busy === 'edit_exchange' ? '换取中...' : '手动完成更新'}
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* SA 令牌 Scope 自动联动提示 */}
            {editingAcc.auth_type === 'service_account' && (
              <div className="mt-2 rounded-md border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 px-3 py-2 text-[11px] text-slate-600 dark:text-zinc-400">
                Service Account 通过本地私钥实时签发 JWT，令牌 Scope 直接联动上方「只读保护」开关（开启 ={' '}
                <code>drive.readonly</code>，关闭 = <code>drive</code>），无需网页重新授权。
              </div>
            )}

            {/* 统一：云端共享盘角色管理（SA 与普通 OAuth 账号通用） */}
            {sharedDrives.length > 0 && (
              <div className="mt-3 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3.5 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
                      云端共享盘角色管理（指定管理员在线调整）
                    </div>
                    <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                      指定任意共享盘管理员账号，为当前账号（{editingAcc.auth_type === 'service_account' ? 'SA' : 'OAuth'}）在线直加、修改或移除在各共享盘的云端角色
                    </div>
                  </div>
                  <div className="inline-flex items-center gap-1.5 text-[11px]">
                    <button
                      type="button"
                      onClick={() =>
                        setEditingAcc({
                          ...editingAcc,
                          roleSelectedDriveIds: sharedDrives.map((d) => d.drive_id),
                        })
                      }
                      className="text-blue-600 hover:underline dark:text-blue-400"
                    >
                      全选
                    </button>
                    <span className="text-slate-300 dark:text-zinc-700">|</span>
                    <button
                      type="button"
                      onClick={() => setEditingAcc({ ...editingAcc, roleSelectedDriveIds: [] })}
                      className="text-slate-500 hover:underline dark:text-zinc-400"
                    >
                      清空
                    </button>
                  </div>
                </div>

                {/* 执行操作的共享盘管理员 */}
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">
                    执行管理员：
                  </span>
                  <select
                    value={editingAcc.roleAdminId}
                    onChange={(e) => setEditingAcc({ ...editingAcc, roleAdminId: e.target.value })}
                    className="h-8 flex-1 min-w-[200px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
                  >
                    <option value="">-- 请选择具备读写权限的共享盘管理员 --</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        {a.name} ({a.email || a.id.slice(0, 8)})
                        {a.read_only_lock ? ' [只读锁已开]' : ''}
                      </option>
                    ))}
                  </select>
                </div>

                {/* 共享盘多选清单 + 当前云端角色 */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                  {sharedDrives.map((d) => {
                    const checked = editingAcc.roleSelectedDriveIds.includes(d.drive_id);
                    const cached = driveRoleMap.get(`${editingAcc.id}::${d.drive_id}`);
                    const badge = formatDriveRoleBadge(cached?.role);
                    return (
                      <label
                        key={d.drive_id}
                        className={`flex items-center justify-between gap-2 rounded-md border px-2.5 py-1.5 text-xs cursor-pointer transition-colors ${
                          checked
                            ? 'border-blue-400 bg-blue-50/70 dark:border-blue-700 dark:bg-blue-950/40'
                            : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 hover:border-slate-300 dark:hover:border-zinc-700'
                        }`}
                      >
                        <span className="flex items-center gap-2 min-w-0">
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={(e) => {
                              const next = e.target.checked
                                ? [...editingAcc.roleSelectedDriveIds, d.drive_id]
                                : editingAcc.roleSelectedDriveIds.filter((x) => x !== d.drive_id);
                              setEditingAcc({ ...editingAcc, roleSelectedDriveIds: next });
                            }}
                            className="rounded border-slate-300 text-blue-600 focus:ring-blue-500"
                          />
                          <span className="truncate font-medium text-slate-800 dark:text-zinc-200">
                            {d.drive_name}
                          </span>
                        </span>
                        <span
                          className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium ${badge.cls}`}
                        >
                          {badge.label}
                        </span>
                      </label>
                    );
                  })}
                </div>

                {/* 目标角色与立即应用 */}
                <div className="flex flex-wrap items-center gap-2 pt-0.5">
                  <span className="text-xs text-slate-600 dark:text-zinc-400 shrink-0">
                    设为角色：
                  </span>
                  <select
                    value={editingAcc.roleTarget}
                    onChange={(e) => setEditingAcc({ ...editingAcc, roleTarget: e.target.value })}
                    className="h-8 flex-1 min-w-[180px] rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 text-xs text-slate-800 dark:text-zinc-100 focus:border-blue-600 focus:outline-none"
                  >
                    <option value="reader">查看者 (reader · 只读)</option>
                    <option value="commenter">评论者 (commenter)</option>
                    <option value="writer">贡献者 (writer · 可上传新增)</option>
                    <option value="fileOrganizer">内容管理员 (fileOrganizer · 可删改移)</option>
                    <option value="organizer">管理员 (organizer · 可拉人改盘)</option>
                    <option value="remove">移除个人直加权限 (remove)</option>
                  </select>
                  <button
                    type="button"
                    disabled={
                      busy === 'edit_drive_roles' ||
                      !editingAcc.roleAdminId ||
                      editingAcc.roleSelectedDriveIds.length === 0
                    }
                    onClick={handleApplyDriveRoles}
                    className="inline-flex h-8 shrink-0 items-center justify-center rounded-md bg-blue-600 hover:bg-blue-700 disabled:opacity-40 disabled:cursor-not-allowed px-3 text-xs font-medium text-white shadow-xs transition-colors"
                  >
                    {busy === 'edit_drive_roles'
                      ? '应用中...'
                      : `应用到所选 (${editingAcc.roleSelectedDriveIds.length})`}
                  </button>
                </div>

                {/* 逐盘执行反馈 */}
                {editingAcc.roleResults.length > 0 && (
                  <div className="space-y-1 rounded-md border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2 text-[11px]">
                    {editingAcc.roleResults.map((r) => {
                      const actLabel =
                        r.action === 'created'
                          ? '已直加'
                          : r.action === 'updated'
                          ? '已更新'
                          : r.action === 'unchanged'
                          ? '已是目标角色'
                          : r.action === 'removed'
                          ? '已移除直加'
                          : r.action === 'not_direct'
                          ? '无直加记录'
                          : '失败';
                      const eff = formatDriveRoleBadge(r.effective_role);
                      return (
                        <div key={r.drive_id} className="space-y-0.5">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <span className="font-medium text-slate-700 dark:text-zinc-200">
                              {r.drive_name}
                            </span>
                            <div className="inline-flex items-center gap-1.5">
                              <span
                                className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                  r.ok
                                    ? 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300'
                                    : 'bg-red-50 text-red-600 dark:bg-red-950/60 dark:text-red-300'
                                }`}
                              >
                                {actLabel}
                              </span>
                              {r.effective_role && (
                                <span
                                  className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${eff.cls}`}
                                >
                                  实测：{eff.label}
                                </span>
                              )}
                            </div>
                          </div>
                          {r.note && (
                            <div className="text-[10.5px] text-amber-700 dark:text-amber-300">
                              提示：{r.note}
                            </div>
                          )}
                          {r.error && (
                            <div className="text-[10.5px] text-red-600 dark:text-red-400">
                              {r.error}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>
        </Modal>
      )}

      {/* 添加账号三合一模态框 */}
      {showAddModal && (
        <Modal
          title="添加 Google 账号凭证"
          widthCls="max-w-2xl"
          onClose={() => setShowAddModal(false)}
        >
          <UnderlineTabs
            tabs={[
              { key: 'oauth', label: 'Google OAuth 在线授权' },
              { key: 'rclone', label: '导入 rclone.conf' },
              { key: 'manual', label: '手动录入 Token' },
            ]}
            active={addTab}
            onChange={setAddTab}
          />

          {addTab === 'oauth' && (
            <div className="space-y-1">
              <FormRow label="账号备注">
                <FieldInput
                  value={draft.account_remark}
                  onChange={(e) => setDraft({ ...draft, account_remark: e.target.value })}
                  className={inputCls}
                />
              </FormRow>
              {oauthAccounts.length > 0 && (
                <FormRow
                  label="复用已有应用凭证"
                  tip="共用同一 OAuth 客户端时可选已有账号，下方密钥可留空自动复用"
                >
                  <FieldSelect
                    value={draft.reuse_account_id || ''}
                    onChange={(e) => setDraft({ ...draft, reuse_account_id: e.target.value })}
                    className={selectCls}
                  >
                    <option value="">不复用（手动填写或使用已保存草稿）</option>
                    {oauthAccounts.map((a) => (
                      <option key={a.id} value={a.id}>
                        复用：{a.name} ({a.email})
                      </option>
                    ))}
                  </FieldSelect>
                </FormRow>
              )}
              <FormRow label="Client ID" required={!draft.reuse_account_id}>
                <FieldInput
                  value={draft.client_id}
                  onChange={(e) => setDraft({ ...draft, client_id: e.target.value })}
                  placeholder={
                    draft.reuse_account_id
                      ? '留空将自动复用上方所选账号的 Client ID'
                      : 'xxx.apps.googleusercontent.com'
                  }
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="Client Secret" required={!draft.reuse_account_id}>
                <SecretInput
                  value={draft.client_secret}
                  onChange={(v) => setDraft({ ...draft, client_secret: v })}
                  placeholder={
                    draft.reuse_account_id
                      ? '留空将自动复用上方所选账号的 Client Secret'
                      : 'GOCSPX-...'
                  }
                />
              </FormRow>
              <FormRow
                label="Redirect URI"
                required
                tip="Web 客户端点当前域名；rclone 桌面端选 127.0.0.1 并手动换取"
              >
                <div className="flex flex-wrap gap-1.5">
                  <FieldInput
                    value={draft.redirect_uri}
                    onChange={(e) => setDraft({ ...draft, redirect_uri: e.target.value })}
                    className={`${inputCls} font-mono text-xs flex-1 min-w-[200px]`}
                  />
                  <button
                    type="button"
                    onClick={() =>
                      setDraft({
                        ...draft,
                        redirect_uri: `${window.location.origin}/api/oauth/callback`,
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    当前域名
                  </button>
                  <button
                    type="button"
                    title="适合复用 rclone / 桌面应用类型 OAuth Client ID（Google 原生放行 127.0.0.1 任意端口，无需在控制台改 URI）"
                    onClick={() =>
                      setDraft({
                        ...draft,
                        redirect_uri: 'http://127.0.0.1:53682/',
                      })
                    }
                    className={btnSecondaryCls}
                  >
                    桌面端 (127.0.0.1)
                  </button>
                  <CopyButton text={draft.redirect_uri} />
                </div>
              </FormRow>
              <FormRow
                label="授权范围"
                tip="按需组合权限：拉树选只读，加人/去重选读写，建号开 GCP 权限"
                group
              >
                <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                      Google Drive 访问
                    </span>
                    <div className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs">
                      {(
                        [
                          { key: 'readonly', label: '只读 (readonly)' },
                          { key: 'readwrite', label: '读写与共享盘管理' },
                          { key: 'none', label: '不申请 Drive' },
                        ] as const
                      ).map((opt) => {
                        const active = addPerms.driveScope === opt.key;
                        return (
                          <button
                            key={opt.key}
                            type="button"
                            onClick={() => {
                              const next = { ...addPerms, driveScope: opt.key };
                              setAddPerms(next);
                              setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                            }}
                            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                              active
                                ? 'bg-blue-600 text-white shadow-xs'
                                : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                            }`}
                          >
                            {opt.label}
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
                    <div>
                      <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                        GCP 自动建 SA 权限{' '}
                        <code className="text-[11px] text-slate-500">(cloud-platform)</code>
                      </div>
                      <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                        自动创建 GCP 项目、批量签发与清理 Service Account 私钥
                      </div>
                    </div>
                    <Switch
                      checked={addPerms.gcpSaBuilder}
                      onChange={(v) => {
                        const next = { ...addPerms, gcpSaBuilder: v };
                        setAddPerms(next);
                        setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                      }}
                    />
                  </div>

                  <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
                    <div>
                      <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                        域名组织群组管理{' '}
                        <code className="text-[11px] text-slate-500">
                          (Cloud Identity / Directory)
                        </code>
                      </div>
                      <div className="text-[11px] text-slate-500 dark:text-zinc-400">
                        仅 Cloud Identity / Workspace 域名管理员账号需要开启
                      </div>
                    </div>
                    <Switch
                      checked={addPerms.orgGroupAdmin}
                      onChange={(v) => {
                        const next = { ...addPerms, orgGroupAdmin: v };
                        setAddPerms(next);
                        setDraft({ ...draft, scope_mode: permsToScopeMode(next) });
                      }}
                    />
                  </div>

                  {buildCustomOAuthScopes(addPerms).length === 0 && (
                    <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
                      请至少选择一项授权权限后再点击生成授权链接。
                    </div>
                  )}
                </div>
              </FormRow>
              {(addPerms.gcpSaBuilder || addPerms.orgGroupAdmin) && (
                <GcpApiEnableCard
                  mode="proactive"
                  clientId={draft.client_id}
                  highlightOrgGroup={draft.scope_mode === 'org_group_admin'}
                />
              )}
              <FormRow label="步骤 1" group>
                <button
                  type="button"
                  disabled={busy !== ''}
                  onClick={handleOpenOAuth}
                  className={btnPrimaryCls}
                >
                  <ExternalLink className="h-3.5 w-3.5" /> 打开 Google 授权页
                </button>
              </FormRow>
              <FormRow
                label="步骤 2 (远程换取)"
                tip="远程部署无法回调 127.0.0.1 时，粘贴授权后完整 URL 换取"
              >
                <div className="flex gap-1.5">
                  <FieldInput
                    value={callbackUrlInput}
                    onChange={(e) => setCallbackUrlInput(e.target.value)}
                    placeholder="粘贴回调 URL (含 ?code=...) 或授权码"
                    className={`${inputCls} font-mono text-xs flex-1`}
                  />
                  <button
                    type="button"
                    disabled={busy !== ''}
                    onClick={handleExchangeCode}
                    className={btnSecondaryCls}
                  >
                    换取 Token
                  </button>
                </div>
              </FormRow>
            </div>
          )}

          {addTab === 'rclone' && (
            <div className="space-y-3">
              <FormRow
                label="配置内容"
                required
                tip="支持粘贴完整 rclone.conf，自动提取密钥、Token 与共享盘"
              >
                <FieldTextarea
                  rows={6}
                  value={rcloneConf}
                  onChange={(e) => setRcloneConf(e.target.value)}
                  placeholder={`[gd]\ntype = drive\nclient_id = ...\nclient_secret = ...\ntoken = {"refresh_token":"..."}\nteam_drive = 0A...`}
                  className={`${textareaCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="导入选项" group>
                <div className="flex flex-wrap gap-6 pt-1">
                  <Switch
                    checked={rcloneReadonly}
                    onChange={setRcloneReadonly}
                    label="启用只读安全锁"
                  />
                  <Switch
                    checked={rcloneAutoDrives}
                    onChange={setRcloneAutoDrives}
                    label="自动添加配置的 team_drive"
                  />
                </div>
              </FormRow>
              <div className="flex justify-end pt-2">
                <button
                  type="button"
                  disabled={busy !== ''}
                  onClick={handleImportRclone}
                  className={btnPrimaryCls}
                >
                  解析并导入
                </button>
              </div>
            </div>
          )}

          {addTab === 'manual' && (
            <div className="space-y-1">
              <FormRow label="备注名称" required>
                <FieldInput
                  value={manualAcc.name}
                  onChange={(e) => setManualAcc({ ...manualAcc, name: e.target.value })}
                  className={inputCls}
                />
              </FormRow>
              <FormRow label="Client ID" required>
                <FieldInput
                  value={manualAcc.client_id}
                  onChange={(e) => setManualAcc({ ...manualAcc, client_id: e.target.value })}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormRow>
              <FormRow label="Client Secret" required>
                <SecretInput
                  value={manualAcc.client_secret}
                  onChange={(v) => setManualAcc({ ...manualAcc, client_secret: v })}
                />
              </FormRow>
              <FormRow label="Refresh Token" required>
                <SecretInput
                  value={manualAcc.refresh_token}
                  onChange={(v) => setManualAcc({ ...manualAcc, refresh_token: v })}
                />
              </FormRow>
              <FormRow label="只读安全锁">
                <div className="pt-1">
                  <Switch
                    checked={manualAcc.read_only_lock}
                    onChange={(v) => setManualAcc({ ...manualAcc, read_only_lock: v })}
                  />
                </div>
              </FormRow>
              <div className="flex justify-end pt-3">
                <button
                  type="button"
                  disabled={busy !== ''}
                  onClick={handleSaveManual}
                  className={btnPrimaryCls}
                >
                  保存账号
                </button>
              </div>
            </div>
          )}
        </Modal>
      )}

      {/* 全部账号 · 无效账号巡检与清理弹窗 */}
      {showAuditModal && (
        <InvalidAccountAuditModal
          onClose={() => setShowAuditModal(false)}
          onCleaned={onRefreshAll}
          notify={notify}
        />
      )}

      {/* 账号列表单/多选 SA 直通联动清理流弹窗 */}
      {directCleanupSas && directCleanupSas.length > 0 && (
        <DirectSaCleanupModal
          selectedSas={directCleanupSas}
          accounts={accounts}
          pools={pools}
          drives={drives}
          onClose={() => setDirectCleanupSas(null)}
          onCleaned={async () => {
            setSelectedSaIds([]);
            await onRefreshAll();
          }}
          notify={notify}
        />
      )}
    </div>
  );
}
