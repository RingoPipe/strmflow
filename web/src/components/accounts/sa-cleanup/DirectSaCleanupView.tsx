import { CheckCircle2, ExternalLink, Loader2, ShieldAlert } from 'lucide-react';
import { CleanupStageList, CleanupStepRows } from '../../CleanupStageList';
import { CopyButton, ProgressBar, inputCls, selectCls } from '../../UiPrimitives';
import type { SaCleanupController } from './useSaCleanupState';

export function DirectSaCleanupView({ ctrl }: { ctrl: SaCleanupController }) {
  const {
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
    groupEmail,
    setGroupEmail,
    orgGroupAdminId,
    setOrgGroupAdminId,
    freeGroups,
    freeGroupsError,
    deleteGcpSas,
    setDeleteGcpSas,
    gcpAccountId,
    setGcpAccountId,
    deleteLocalSas,
    setDeleteLocalSas,
    busy,
    report,
    setReport,
    activeJob,
    isFreeGroupEmailInput,
    saEmailsText,
  } = ctrl;

  return (
    <div className="space-y-3 text-xs">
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

      <CleanupStageList
        stages={[
          {
            id: 'stage-1',
            title: '收回共享盘直加权限',
            description: '仅收回所选 SA 的个人直加记录，不会把任何群组踢出共享盘。',
            checked: revokeDrive,
            onToggle: (checked) => {
              setRevokeDrive(checked);
              setReport(null);
            },
            children: revokeDrive ? (
              <div className="space-y-2">
                <select
                  aria-label="共享盘管理员"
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
            title: '从群组移出所选 SA',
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
                  aria-label="目标群组邮箱"
                  value={groupEmail}
                  onChange={(e) => {
                    setGroupEmail(e.target.value);
                    setReport(null);
                  }}
                  placeholder="目标群组邮箱（域名群或 xxx@googlegroups.com）"
                  className={`${inputCls} lg:h-8 text-xs font-mono`}
                />
                {freeGroupsError && (
                  <div role="alert" className="text-[11px] text-amber-700 dark:text-amber-300">
                    免费群组列表加载失败：{freeGroupsError}（仍可手动填写群组邮箱）
                  </div>
                )}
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
                    aria-label="域名群组管理员"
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
            title: '删除 GCP 云端 SA（保留项目）',
            description: `仅永久删除所选的 ${selectedSas.length} 个云端 Service Account，不影响 GCP 项目与其他 SA。`,
            checked: deleteGcpSas,
            onToggle: (checked) => {
              setDeleteGcpSas(checked);
              setReport(null);
            },
            children: deleteGcpSas ? (
              <select
                aria-label="GCP 建号账号"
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
            title: '删除本地 SA 并自动移出所有所属号池',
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
          <ProgressBar
            label={activeJob?.phase || 'SA 联动清理进度'}
            value={
              activeJob && activeJob.total && activeJob.total > 0
                ? Math.min(100, Math.round((activeJob.processed / activeJob.total) * 100))
                : null
            }
            valueText={
              activeJob && activeJob.total && activeJob.total > 0
                ? `${activeJob.processed} / ${activeJob.total}`
                : activeJob?.phase || '正在执行 SA 联动清理流'
            }
            trackClassName="h-1.5 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-zinc-800"
            fillClassName="h-full bg-blue-600 transition-all"
            indeterminateClassName="h-full w-[45%] bg-blue-600 animate-pulse"
          />
        </div>
      )}

      {report && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2 font-semibold text-slate-800 dark:text-zinc-100">
            <span className="inline-flex items-center gap-1.5">
              {report.dry_run ? (
                <ShieldAlert className="h-4 w-4 text-amber-600 dark:text-amber-400" />
              ) : (
                <CheckCircle2 className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
              )}
              {report.dry_run
                ? '演练预览 (Dry-Run) 结果（尚未改动任何云端或本地数据）'
                : '联动清理已执行完成'}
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
                免费群组 <b>{report.org_group_email}</b> 需在 Google Groups 网页手动移出所选
                SA（已自动保留群组本身不动）：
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
}
