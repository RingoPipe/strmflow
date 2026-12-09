import { useEffect, useMemo, useState } from 'react';
import {
  Check,
  ExternalLink,
  Loader2,
  RefreshCw,
  ShieldCheck,
  Users,
  X,
} from 'lucide-react';
import { api } from '../../api';
import type {
  DriveAdminCheckItem,
  DriveRecord,
  GoogleAccount,
  OrgGroupBrief,
  SaProvisionAuthMode,
} from '../../types';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Switch,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import { getAccountScopeTags } from './accountFilters';
import { getErrorMessage } from '../../utils/error';

export type SaDriveRoleOption = 'reader' | 'fileOrganizer' | 'contributor';

export interface SaAuthModeConfiguratorProps {
  variant: 'wizard' | 'pool_modal';
  oauthAccounts: GoogleAccount[];
  teamDrives: DriveRecord[];
  authMode: SaProvisionAuthMode;
  onAuthModeChange: (mode: SaProvisionAuthMode) => void;
  orgGroupAccountId: string;
  onOrgGroupAccountIdChange: (id: string) => void;
  groupEmail: string;
  onGroupEmailChange: (email: string) => void;
  groupName?: string;
  onGroupNameChange?: (name: string) => void;
  createGroupIfMissing?: boolean;
  onCreateGroupIfMissingChange?: (val: boolean) => void;
  driveAdminAccountId: string;
  onDriveAdminAccountIdChange: (id: string) => void;
  driveRole: SaDriveRoleOption;
  onDriveRoleChange: (role: SaDriveRoleOption) => void;
  selectedDriveIds: string[];
  onSelectedDriveIdsChange: (ids: string[]) => void;
  fallbackFreeGroupScanAccountId?: string;
  checkPoolId?: string;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function SaAuthModeConfigurator({
  variant,
  oauthAccounts,
  teamDrives,
  authMode,
  onAuthModeChange,
  orgGroupAccountId,
  onOrgGroupAccountIdChange,
  groupEmail,
  onGroupEmailChange,
  groupName = 'StrmFlow SA Pool',
  onGroupNameChange,
  createGroupIfMissing = true,
  onCreateGroupIfMissingChange,
  driveAdminAccountId,
  onDriveAdminAccountIdChange,
  driveRole,
  onDriveRoleChange,
  selectedDriveIds,
  onSelectedDriveIdsChange,
  fallbackFreeGroupScanAccountId = '',
  checkPoolId,
  notify,
}: SaAuthModeConfiguratorProps) {
  const isWizard = variant === 'wizard';

  const [orgGroups, setOrgGroups] = useState<OrgGroupBrief[]>([]);
  const [loadingOrgGroups, setLoadingOrgGroups] = useState(false);
  const [freeGroups, setFreeGroups] = useState<
    { email: string; drive_names: string[]; source: string; manage_url: string }[]
  >([]);
  const [loadingFreeGroups, setLoadingFreeGroups] = useState(false);
  const [driveChecks, setDriveChecks] = useState<DriveAdminCheckItem[]>([]);
  const [checkingDrives, setCheckingDrives] = useState(false);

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
    } catch (e: unknown) {
      if (showToast) notify('error', getErrorMessage(e, '反查免费群组失败'));
    } finally {
      setLoadingFreeGroups(false);
    }
  };

  useEffect(() => {
    if (isWizard && authMode === 'free_group') {
      void handleLoadFreeGroups(driveAdminAccountId, false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isWizard, authMode, driveAdminAccountId]);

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
        pool_id: checkPoolId || undefined,
      });
      setDriveChecks(items);
      notify('success', `已完成 ${items.length} 个共享盘的管理权限与 600 成员水位预检`);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setCheckingDrives(false);
    }
  };

  const toggleDrive = (did: string) => {
    onSelectedDriveIdsChange(
      selectedDriveIds.includes(did)
        ? selectedDriveIds.filter((x) => x !== did)
        : [...selectedDriveIds, did]
    );
  };

  const driveCheckMap = useMemo(() => {
    const m = new Map<string, DriveAdminCheckItem>();
    driveChecks.forEach((c) => m.set(c.drive_id, c));
    return m;
  }, [driveChecks]);

  const geTrim = groupEmail.trim();
  const isFreeEmail =
    geTrim.toLowerCase().endsWith('@googlegroups.com') && geTrim.indexOf('@') > 0;
  const freeGroupSlug = isFreeEmail ? geTrim.slice(0, geTrim.indexOf('@')) : '';
  const scanAdminId = driveAdminAccountId || fallbackFreeGroupScanAccountId;

  if (!isWizard) {
    return (
      <>
        <FormRow label="授权模式" group>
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
                onClick={() => onAuthModeChange(m.key)}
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
                <FieldSelect
                  value={orgGroupAccountId}
                  onChange={(e) => {
                    onOrgGroupAccountIdChange(e.target.value);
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
                </FieldSelect>
                <button
                  type="button"
                  disabled={loadingOrgGroups || !orgGroupAccountId}
                  onClick={() => void handleLoadOrgGroups(orgGroupAccountId)}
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
                <FieldInput
                  value={groupEmail}
                  onChange={(e) => onGroupEmailChange(e.target.value)}
                  placeholder="sa-pool@your-domain.com"
                  className={`${inputCls} font-mono text-xs`}
                />
                {orgGroups.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {orgGroups.map((g) => (
                      <button
                        key={g.email}
                        type="button"
                        onClick={() => onGroupEmailChange(g.email)}
                        className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                          geTrim.toLowerCase() === g.email.toLowerCase()
                            ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                            : 'border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 text-slate-600 dark:text-zinc-300 hover:border-indigo-400'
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
          </>
        )}

        {authMode === 'free_group' && (
          <FormRow
            label="免费群组邮箱 (选填)"
            tip="可留空仅输出分批复制清单，或填入 @googlegroups.com 群组邮箱"
          >
            <FieldInput
              value={groupEmail}
              onChange={(e) => onGroupEmailChange(e.target.value)}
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
          <FieldSelect
            value={driveAdminAccountId}
            onChange={(e) => onDriveAdminAccountIdChange(e.target.value)}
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
          </FieldSelect>
        </FormRow>

        {(authMode === 'direct_sa' || driveAdminAccountId) && (
          <>
            <FormRow label="授予角色">
              <FieldSelect
                value={driveRole}
                onChange={(e) => onDriveRoleChange(e.target.value as SaDriveRoleOption)}
                className={selectCls}
              >
                <option value="reader">查看者 (Viewer · 只读拉树与拉元数据)</option>
                <option value="fileOrganizer">
                  内容管理员 (Content Manager · 可去重与回传)
                </option>
                <option value="contributor">贡献者 (Contributor · 仅可读/上传)</option>
              </FieldSelect>
            </FormRow>
            <FormRow label="目标共享盘" group>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                {teamDrives.map((d) => {
                  const checked = selectedDriveIds.includes(d.drive_id);
                  return (
                    <label
                      key={d.drive_id}
                      className="flex items-center gap-2 rounded border border-slate-200 dark:border-zinc-800 px-2.5 py-1.5 text-xs cursor-pointer"
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleDrive(d.drive_id)}
                      />
                      <span className="truncate">{d.drive_name}</span>
                    </label>
                  );
                })}
              </div>
            </FormRow>
          </>
        )}
      </>
    );
  }

  return (
    <>
      <div className="flex flex-wrap items-center gap-4" role="radiogroup" aria-label="共享盘授权方式">
        {(
          [
            {
              key: 'org_group',
              title: '域名组织群组',
              hint: 'API 自动拉入自域名群组',
            },
            {
              key: 'free_group',
              title: '免费 Google 群组',
              hint: '生成 10 个一批复制清单',
            },
            {
              key: 'direct_sa',
              title: '管理员直加共享盘',
              hint: '由管理员直加 SA 至共享盘',
            },
            {
              key: 'generate_only',
              title: '仅建号不授权',
              hint: '仅签发 SA 并入号池',
            },
          ] as const
        ).map((m) => {
          const active = authMode === m.key;
          return (
            <label
              key={m.key}
              title={m.hint}
              className={`inline-flex items-center gap-2 rounded-md border px-3 py-1.5 text-xs cursor-pointer transition-colors ${
                active
                  ? 'border-blue-500 bg-white dark:bg-zinc-900 text-blue-600 dark:text-blue-400 font-medium'
                  : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:border-slate-300 dark:hover:border-zinc-700'
              }`}
            >
              <input
                type="radio"
                name="sa_auth_mode"
                checked={active}
                onChange={() => onAuthModeChange(m.key)}
                className="h-3.5 w-3.5 text-blue-600 border-slate-300 dark:border-zinc-600 focus:ring-blue-500"
              />
              <span>{m.title}</span>
            </label>
          );
        })}
      </div>

      {authMode === 'org_group' && (
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-1 bg-slate-50/40 dark:bg-zinc-900/40">
          <FormRow
            label="域名群组管理员 (C)"
            required
            tip="具备 Cloud Identity / Workspace 群组管理权限的 OAuth 账号"
          >
            <FieldSelect
              value={orgGroupAccountId}
              onChange={(e) => onOrgGroupAccountIdChange(e.target.value)}
              className={selectCls}
            >
              <option value="">-- 请选择域名群组管理员 OAuth 账号 --</option>
              {oauthAccounts.map((a) => {
                const tags = getAccountScopeTags(a);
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
            tip="如 sa-pool@your-domain.com，需在后台允许外部成员"
            group
          >
            <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
              <input
                value={groupEmail}
                onChange={(e) => onGroupEmailChange(e.target.value)}
                placeholder="sa-pool@your-domain.com"
                className={`${inputCls} font-mono text-xs`}
              />
              <input
                value={groupName}
                onChange={(e) => onGroupNameChange?.(e.target.value)}
                placeholder="群组显示名（新建时使用）"
                className={inputCls}
              />
            </div>
          </FormRow>
          <FormRow label="群组不存在时">
            <div className="pt-1">
              <Switch
                checked={createGroupIfMissing}
                onChange={(v) => onCreateGroupIfMissingChange?.(v)}
                label="自动调用 Admin Directory API 创建该群组并尝试开启外部成员"
              />
            </div>
          </FormRow>
        </div>
      )}

      {authMode === 'free_group' && (
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-2 bg-slate-50/40 dark:bg-zinc-900/40">
          <FormRow
            label="已有 / 新建免费群邮箱 (选填)"
            tip="可直接填 @googlegroups.com，或点右侧按钮反查/查看免费群"
          >
            <div className="space-y-2">
              <div className="flex flex-wrap gap-2">
                <FieldInput
                  value={groupEmail}
                  onChange={(e) => onGroupEmailChange(e.target.value)}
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
                  <span className="text-[11px] text-ink-muted">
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
                        onClick={() => onGroupEmailChange(fg.email)}
                        className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] transition-colors ${
                          active
                            ? 'border-indigo-500 bg-indigo-50 dark:bg-indigo-950/60 text-indigo-700 dark:text-indigo-200 font-medium'
                            : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-700 dark:text-zinc-300 hover:border-indigo-300'
                        }`}
                      >
                        <span className="font-mono">{fg.email}</span>
                        <span className="text-[10px] text-ink-muted">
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
      )}

      {authMode !== 'generate_only' && (
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-2 bg-white dark:bg-zinc-900/30">
          <FormRow
            label={
              authMode === 'direct_sa' ? '共享盘管理员账号 (B)' : '共享盘管理员 (B · 选填)'
            }
            required={authMode === 'direct_sa'}
            tip={
              authMode === 'direct_sa'
                ? '需具备目标共享盘管理员权限及读写 OAuth 授权'
                : '留空则跳过自动加盘，选管理员后将自动授权勾选的共享盘'
            }
          >
            <div className="flex flex-wrap gap-2">
              <FieldSelect
                value={driveAdminAccountId}
                onChange={(e) => {
                  onDriveAdminAccountIdChange(e.target.value);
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
                  const tags = getAccountScopeTags(a);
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
                group
              >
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
                      onClick={() => onDriveRoleChange(r.key)}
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
                  <div className="text-xs text-ink-muted">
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
                                  className={`inline-flex items-center gap-1 text-[10px] font-mono px-1.5 py-0.5 rounded ${
                                    chk.error || !chk.can_manage_members
                                      ? 'bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300'
                                      : chk.total_members > 550
                                        ? 'bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300'
                                        : 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300'
                                  }`}
                                >
                                  {chk.error ? (
                                    '检测失败'
                                  ) : chk.can_manage_members ? (
                                    <>
                                      <span>管理员</span>
                                      <Check className="h-3.5 w-3.5 shrink-0" />
                                      <span>· {chk.total_members}/600</span>
                                    </>
                                  ) : (
                                    <>
                                      <span>非管理员</span>
                                      <X className="h-3.5 w-3.5 shrink-0" />
                                    </>
                                  )}
                                </span>
                              )}
                            </div>
                            <div className="text-[11px] font-mono text-ink-muted truncate">
                              {d.drive_id}
                              {chk && !chk.error && (
                                <span className="ml-2 text-ink-muted">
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
    </>
  );
}
