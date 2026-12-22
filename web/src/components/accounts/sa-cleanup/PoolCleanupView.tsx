import { CheckCircle2, ExternalLink, Loader2, RefreshCw, ShieldOff } from 'lucide-react';
import { CleanupStageList } from '../../CleanupStageList';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { ProgressBar } from '../../ui/ProgressBar';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnDangerCls, btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { PoolCleanupDetailedReport } from './PoolCleanupDetailedReport';
import type { SaCleanupController } from './useSaCleanupState';

export function PoolCleanupView({ ctrl }: { ctrl: SaCleanupController }) {
  const {
    oauthAccounts,
    sharedDrives,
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
    handleOrgGroupAdminChange,
    orgGroups,
    loadingOrgGroups,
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
    fieldErrors,
    handleLoadOrgGroups,
    handlePreview,
    handleConfirmPoolExecute,
  } = ctrl;

  return (
    <div className="space-y-3">
      <p className="text-xs text-ink-muted">
        需先执行 Dry-Run 预览核对清单，不删个人管理员或 GCP 项目。
      </p>

      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '收回共享盘权限（直加 SA、域名群组与免费群组）',
            badge: 'Drive API · 免人机',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              setReport(null);
            },
            children: revokeDrive ? (
              <div className="space-y-2.5">
                <FormRow label="共享盘管理员" required error={fieldErrors.driveAdminId}>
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
                <FormRow label="目标共享盘" error={fieldErrors.selectedDriveIds} group>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
                    {sharedDrives.map((d) => {
                      const checked = selectedDriveIds.includes(d.drive_id);
                      return (
                        <label
                          key={d.drive_id}
                          className="flex items-center gap-2 rounded border border-border-default px-2.5 py-1.5 text-xs cursor-pointer"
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
            title: '群组清理（可选填关联群组邮箱）',
            children: (
              <div className="space-y-2.5">
                <FormRow
                  label="域名群组管理员"
                  error={fieldErrors.orgGroupAdminId}
                  tip="清理域名群组时必填，免费群组可不选"
                >
                  <div className="flex gap-2">
                    <FieldSelect
                      value={orgGroupAdminId}
                      onChange={(e) => handleOrgGroupAdminChange(e.target.value)}
                      className={selectCls}
                    >
                      <option value="">-- 可选：域名群组管理员账号 --</option>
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
                  error={fieldErrors.groupEmail}
                  tip="将从共享盘移出该群组，域名群可删成员"
                  extra="收回共享盘权限时会一并移出该群组；自有域名群组可在下方勾选移出成员或删除群组。"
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
                      <ToggleButtonGroup
                        ariaLabel="选用已有组织群组"
                        className="flex flex-wrap gap-1.5"
                      >
                        {orgGroups.map((g) => (
                          <ToggleButton
                            key={g.email}
                            pressed={groupEmail.trim().toLowerCase() === g.email.toLowerCase()}
                            onClick={() => {
                              setGroupEmail(g.email);
                              setReport(null);
                            }}
                            className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                              groupEmail.trim().toLowerCase() === g.email.toLowerCase()
                                ? 'border-ink-primary bg-surface-subtle text-ink-primary font-medium'
                                : 'border-border-default bg-surface-subtle text-slate-600 dark:text-zinc-300 hover:border-slate-300'
                            }`}
                          >
                            {g.email}
                            {g.direct_members_count != null ? ` (${g.direct_members_count}人)` : ''}
                          </ToggleButton>
                        ))}
                      </ToggleButtonGroup>
                    )}
                  </div>
                </FormRow>

                {isFreeGroupEmailInput ? (
                  <div className="rounded-md border border-border-default bg-surface-subtle/70 px-3 py-2 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-2">
                    <span>
                      免费 <code>@googlegroups.com</code> 群组可通过上方「收回共享盘权限」
                      从共享盘移出；如需删除群成员请前往网页端。
                    </span>
                    <a
                      href={freeGroupManageUrl}
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex items-center gap-1 rounded border border-control-border bg-surface-card px-2 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-surface-subtle"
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
            title: '删除 GCP 云端 Service Account（保留 GCP 项目本身）',
            badge: 'IAM API · 仅删用户自建 SA',
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              setReport(null);
            },
            children: deleteGcpSas ? (
              <div className="space-y-2">
                <div className="text-[11px] text-ink-muted">
                  云端 SA 删除后本地私钥立即失效，建议同时勾选本地记录清理。
                </div>
                <FormRow label="GCP 建号账号" required error={fieldErrors.gcpAccountId}>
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
            title: 'StrmFlow 本地记录清理（可选）',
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
          {busy === 'preview' ? `正在 Dry-Run 预览 (${elapsedSec}s)...` : '演练预览 (Dry-Run)'}
        </button>
        {report && !report.dry_run && report.errors.length === 0 ? (
          <span className="inline-flex items-center gap-1.5 h-7 rounded-md border border-border-success bg-surface-success px-3 text-xs font-semibold text-ink-success">
            <CheckCircle2 className="h-3.5 w-3.5" />
            本次清理已执行完毕 ({report.total_executed}/{report.total_matched})
          </span>
        ) : (
          <button
            type="button"
            disabled={Boolean(busy) || !report || !report.dry_run || report.total_matched === 0}
            onClick={() => void handleConfirmPoolExecute()}
            className={btnDangerCls}
          >
            {busy === 'execute' ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <ShieldOff className="h-3.5 w-3.5" />
            )}
            {busy === 'execute'
              ? `正在执行云端清理 (${elapsedSec}s)...`
              : `确认执行清理 (${report?.dry_run ? report.total_matched : 0})`}
          </button>
        )}
      </div>

      {busy && (
        <div className="rounded-lg border border-border-default bg-surface-subtle/70 p-3.5 space-y-2">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-800 dark:text-zinc-100">
              <Loader2 className="h-4 w-4 animate-spin shrink-0 text-ink-success" />
              <span>
                {busy === 'execute'
                  ? '正在执行云端与本地清理，请勿关闭窗口…'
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
              <ProgressBar
                label={busy === 'execute' ? '号池云端与本地清理进度' : '号池清理演练扫描进度'}
                value={Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))}
                valueText={`已完成 ${activeJob.processed} / ${activeJob.total}`}
                tone="good"
                trackClassName="h-2 w-full overflow-hidden rounded-full bg-surface-subtle"
                fillClassName="h-full rounded-full bg-indicator-good transition-all duration-300"
              />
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
            <ProgressBar
              label={busy === 'execute' ? '号池云端与本地清理进度' : '号池清理演练扫描进度'}
              value={null}
              valueText={activeJob?.phase || (busy === 'execute' ? '正在执行清理' : '正在扫描')}
              tone="good"
              trackClassName="h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle"
              indeterminateClassName="h-full w-1/3 rounded-full bg-indicator-good animate-pulse"
            />
          )}
        </div>
      )}

      {report && <PoolCleanupDetailedReport report={report} resultRef={resultRef} />}
    </div>
  );
}
