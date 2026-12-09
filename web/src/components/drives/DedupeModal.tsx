import { AlertTriangle, Eye, Loader2, Play, Square, Trash2 } from 'lucide-react';
import type { AccountPool, GoogleAccount, SizeMismatchPolicy } from '../../types';
import {
  autoCloudWriteStreams,
  formatPerAccountLoad,
  hardCloudWriteStreamCap,
  recommendedCloudWriteStreamCap,
  resolveCarrierSummary,
} from '../../utils/streamCalibration';
import {
  FieldInput,
  FormRow,
  Modal,
  Switch,
  btnDangerCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import { formatBytes } from './driveHelpers';
import type { DriveTreeController } from './useDriveTree';

export function DedupeModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    dupDriveId,
    dupSummary,
    showDedupeModal,
    setShowDedupeModal,
    dedupeOpts,
    setDedupeOpts,
    runningDedupe,
    dedupeReport,
    setDedupeReport,
    openEditDriveModal,
    controlDriveJob,
    runDedupeAction,
  } = ctrl;

  if (!showDedupeModal) return null;

  return (
    <>
      {showDedupeModal && (() => {
        const dupDrv = drives.find((d) => d.drive_id === dupDriveId);
        const primaryAcc = dupDrv
          ? accounts.find((a) => a.id === dupDrv.account_id)
          : undefined;
        const roleKey = (aid: string) =>
          accountDriveRoles.find((r) => r.account_id === aid && r.drive_id === dupDriveId);

        const isAccWritable = (acc?: GoogleAccount) => {
          if (!acc || acc.enabled === false || acc.read_only_lock) return false;
          const r = roleKey(acc.id);
          if (r && r.role !== 'error') return r.can_trash_move;
          return true;
        };

        const summarizePool = (pool: AccountPool) => {
          let writableReady = 0;
          let contentMgrs = 0;
          let viewers = 0;
          for (const aid of pool.account_ids) {
            const acc = accounts.find((a) => a.id === aid);
            const r = roleKey(aid);
            if (isAccWritable(acc)) writableReady++;
            if (r && (r.role === 'manager' || r.role === 'content_manager')) contentMgrs++;
            else if (r && (r.role === 'viewer' || r.role === 'commenter')) viewers++;
          }
          return { writableReady, contentMgrs, viewers, total: pool.account_ids.length };
        };

        const chosenWritePool = dedupeOpts.write_pool_id
          ? pools.find((p) => p.id === dedupeOpts.write_pool_id)
          : undefined;
        const boundPool = dupDrv?.pool_id
          ? pools.find((p) => p.id === dupDrv.pool_id)
          : undefined;

        let effectiveWritableCount = 0;
        let writeSourceDesc = '';
        if (chosenWritePool) {
          const s = summarizePool(chosenWritePool);
          effectiveWritableCount = s.writableReady;
          writeSourceDesc = `指定号池「${chosenWritePool.name}」：${s.writableReady} 个可写账号（内容管理员 ${s.contentMgrs} / 查看者 ${s.viewers}）`;
        } else {
          const boundSum = boundPool ? summarizePool(boundPool) : null;
          if (boundPool && boundSum && boundSum.writableReady > 0) {
            effectiveWritableCount = boundSum.writableReady;
            writeSourceDesc = `自动使用绑定号池「${boundPool.name}」内的 ${boundSum.writableReady} 个可写账号`;
          } else if (isAccWritable(primaryAcc)) {
            effectiveWritableCount = 1;
            writeSourceDesc = `自动回落网盘主账号「${primaryAcc?.name || dupDrv?.account_id || ''}」（单可写号）`;
          } else {
            effectiveWritableCount = 0;
            writeSourceDesc = primaryAcc?.read_only_lock
              ? `主账号「${primaryAcc.name}」已开只读锁，且绑定号池内无可用内容管理员`
              : '当前所选通道无可用内容管理员/读写账号';
          }
        }
        const dedupeWriteBlocked = effectiveWritableCount === 0;
        const activeDedupeJob = activeJobs.find(
          (j) => j.kind === 'drive_dedupe' && j.target_id === dupDriveId
        );
        const dedupeJobPct =
          activeDedupeJob && typeof activeDedupeJob.total === 'number' && activeDedupeJob.total > 0
            ? Math.min(99, Math.round((activeDedupeJob.processed / activeDedupeJob.total) * 100))
            : null;

        return (
        <Modal
          title="一键整合（合并同名目录 / 去重 / 清理空项）"
          widthCls="max-w-3xl"
          onClose={() => setShowDedupeModal(false)}
          footer={
            <div className="flex w-full flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[11px] text-slate-500 dark:text-zinc-400">
                {activeDedupeJob ? (
                  <span className="inline-flex items-center gap-1.5 text-blue-600 dark:text-blue-400 font-medium">
                    <Loader2 className="h-3 w-3 animate-spin shrink-0" />
                    后台整合执行中{dedupeJobPct !== null ? `（${dedupeJobPct}%）` : ''}，可随时关闭本弹窗
                  </span>
                ) : dedupeWriteBlocked ? (
                  <>
                    <span
                      title={writeSourceDesc}
                      className="inline-flex items-center gap-1 rounded-full border border-amber-200/80 dark:border-amber-800/70 bg-amber-50/70 dark:bg-amber-950/40 px-2 py-0.5 text-amber-700 dark:text-amber-300 font-medium"
                    >
                      <AlertTriangle className="h-3 w-3 shrink-0" />
                      无可用可写账号 · 仅预览
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        setShowDedupeModal(false);
                        if (dupDrv) openEditDriveModal(dupDrv);
                      }}
                      className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
                    >
                      换绑读写账号
                    </button>
                  </>
                ) : !dedupeReport || !dedupeReport.dry_run ? (
                  <span className="text-blue-600 dark:text-blue-400">
                    请先点击「生成预览 (Dry-Run)」确认方案后再执行整合（移入回收站 30 天可恢复）
                  </span>
                ) : (
                  <span>所有移除项均移入 Google Drive 回收站（30 天可恢复）</span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setShowDedupeModal(false)}
                  className={btnSecondaryCls}
                >
                  {runningDedupe || activeDedupeJob ? '后台运行并关闭' : '关闭'}
                </button>
                <button
                  type="button"
                  disabled={runningDedupe}
                  onClick={() => runDedupeAction(true)}
                  className={btnSecondaryCls}
                >
                  <Eye className="h-3.5 w-3.5" />
                  {runningDedupe ? '计算中...' : '生成预览 (Dry-Run)'}
                </button>
                <button
                  type="button"
                  disabled={
                    runningDedupe ||
                    Boolean(activeDedupeJob) ||
                    dedupeWriteBlocked ||
                    !dedupeReport ||
                    !dedupeReport.dry_run
                  }
                  title={
                    activeDedupeJob
                      ? '当前网盘已有正在运行的一键整合任务，请在顶部进度条查看或停止'
                      : dedupeWriteBlocked
                      ? writeSourceDesc
                      : !dedupeReport || !dedupeReport.dry_run
                      ? '请先点击「生成预览 (Dry-Run)」确认方案后再执行'
                      : '在后台异步执行真实云端整合'
                  }
                  onClick={() => runDedupeAction(false)}
                  className={btnPrimaryCls}
                >
                  <Play className="h-3.5 w-3.5" />
                  {activeDedupeJob
                    ? '后台执行中'
                    : runningDedupe
                    ? '启动中...'
                    : '确认执行整合'}
                </button>
              </div>
            </div>
          }
        >
          <div className="space-y-3">
            {activeDedupeJob && (
              <div className="rounded-lg border border-blue-200 dark:border-blue-900/70 bg-blue-50/70 dark:bg-blue-950/30 p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 min-w-0">
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-600 dark:text-blue-400 shrink-0" />
                  <div className="min-w-0">
                    <div className="font-medium text-blue-900 dark:text-blue-200 truncate">
                      {activeDedupeJob.phase || '正在后台执行一键整合去重...'}
                    </div>
                    <div className="text-[11px] text-blue-700/80 dark:text-blue-300/80">
                      任务在后台独立运行，关闭本弹窗不会中断任务（
                      {dedupeJobPct !== null
                        ? `进度 ${dedupeJobPct}% · ${activeDedupeJob.processed}/${activeDedupeJob.total}`
                        : `已处理 ${activeDedupeJob.processed}`}
                      ）
                    </div>
                  </div>
                </div>
                {activeDedupeJob.state !== 'cancelling' && (
                  <button
                    type="button"
                    onClick={() => void controlDriveJob(activeDedupeJob, 'cancel')}
                    className="inline-flex items-center gap-1 rounded border border-rose-200 dark:border-rose-900/70 bg-white dark:bg-zinc-900 px-2 py-1 text-[11px] font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-50 dark:hover:bg-rose-950/50 transition-colors shrink-0"
                  >
                    <Square className="h-2.5 w-2.5" /> 停止任务
                  </button>
                )}
              </div>
            )}
            <FormRow
              label="限定目录前缀（可选）"
              tip="留空整理整盘；可填子目录如 /pilipili/动漫 或 /_strmflow_e2e_test，仅整理该目录及内部文件"
            >
              <FieldInput
                value={dedupeOpts.path_prefix}
                onChange={(e) => {
                  setDedupeReport(null);
                  setDedupeOpts({ ...dedupeOpts, path_prefix: e.target.value });
                }}
                placeholder="留空 = 整理整个网盘"
                className={`${inputCls} font-mono text-xs`}
              />
            </FormRow>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/50 p-3">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    合并同名文件夹
                  </div>
                  <div className="text-[11px] text-slate-500">
                    将同名目录内容合并到同一文件夹，多余空目录移入回收站
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.merge_duplicate_dirs}
                  ariaLabel="合并同名文件夹"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, merge_duplicate_dirs: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理重复文件
                  </div>
                  <div className="text-[11px] text-slate-500">
                    大小与 MD5 一致时保留最新一份，其余移入回收站
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.dedupe_identical_files}
                  ariaLabel="清理重复文件"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, dedupe_identical_files: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理 0 字节文件
                  </div>
                  <div className="text-[11px] text-slate-500">
                    自动跳过 Google Docs 和快捷方式
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.clean_zero_byte_files}
                  ariaLabel="清理 0 字节文件"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, clean_zero_byte_files: v });
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                    清理空文件夹
                  </div>
                  <div className="text-[11px] text-slate-500">
                    移入回收站前会通过只读 SA 池再次确认云端目录为空
                  </div>
                </div>
                <Switch
                  checked={dedupeOpts.clean_empty_dirs}
                  ariaLabel="清理空文件夹"
                  onChange={(v) => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, clean_empty_dirs: v });
                  }}
                />
              </div>
            </div>

            <FormRow
              label="同名但内容/大小不同文件的处理方式"
              tip="所有策略均会先排除 0B 残缺空文件，再对正常非空文件执行保留规则"
              group
            >
              <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                {(
                  [
                    {
                      value: 'smart_by_type' as SizeMismatchPolicy,
                      title: '按类型智能保留（推荐）',
                      desc: 'NFO/海报/字幕留最新且正常(非0B)，视频留体积最大',
                    },
                    {
                      value: 'keep_newest_valid' as SizeMismatchPolicy,
                      title: '保留最新且正常（非 0B）',
                      desc: '排除 0B 后按修改时间最新保留，同时间取体积较大',
                    },
                    {
                      value: 'keep_largest' as SizeMismatchPolicy,
                      title: '保留最大份',
                      desc: '保留体积最大的一份，其余移入回收站',
                    },
                    {
                      value: 'rename_keep_all' as SizeMismatchPolicy,
                      title: '改名全部保留',
                      desc: '最大份保持原名，其余自动重命名共存',
                    },
                    {
                      value: 'skip' as SizeMismatchPolicy,
                      title: '跳过，暂不处理',
                      desc: '不做修改，仅在结果中列出时间与体积差异',
                    },
                  ] as const
                ).map((opt) => {
                  const active = dedupeOpts.size_mismatch_policy === opt.value;
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={() => {
                        setDedupeReport(null);
                        setDedupeOpts({ ...dedupeOpts, size_mismatch_policy: opt.value });
                      }}
                      className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                        active
                          ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/40'
                          : 'border-slate-200 dark:border-zinc-800 hover:border-slate-300'
                      }`}
                    >
                      <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                        {opt.title}
                      </div>
                      <div className="mt-0.5 text-[11px] text-slate-500">{opt.desc}</div>
                    </button>
                  );
                })}
              </div>
            </FormRow>

            <FormRow
              label="写入流载体与流数"
              tip="云端回收/搬移/改名需要共享盘「内容管理员」或「管理员」权限且未开启本地只读锁；单可写号推荐上限 6 流（自动 4 流），多可写号池推荐上限 12 流（自动 6～8 流）"
              group
            >
              {(() => {
                const effN = Math.max(1, effectiveWritableCount);
                const recWriteCap = recommendedCloudWriteStreamCap(effN);
                const hardWriteCap = hardCloudWriteStreamCap(effN);
                const autoWrite = autoCloudWriteStreams(effN);
                const allowOver = Boolean(dedupeOpts.allow_over_cap);
                const effWriteCap = allowOver ? hardWriteCap : recWriteCap;
                const manualVal = dedupeOpts.concurrency ?? 0;
                return (
                  <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/60 dark:bg-zinc-900/50 p-2.5 space-y-2">
                    <div className="grid grid-cols-1 sm:grid-cols-[1fr_auto] gap-2 items-center">
                      <select
                        aria-label="选择写入流载体号池"
                        value={dedupeOpts.write_pool_id || ''}
                        onChange={(e) => {
                          setDedupeReport(null);
                          setDedupeOpts({ ...dedupeOpts, write_pool_id: e.target.value });
                        }}
                        className={selectCls}
                      >
                        <option value="">
                          自动选择（优先绑定池内可写内容管理员，否则主账号）
                        </option>
                        {pools.map((p) => {
                          const s = summarizePool(p);
                          return (
                            <option key={p.id} value={p.id}>
                              {p.name}（可写 {s.writableReady} / 内容管理员 {s.contentMgrs} / 查看者{' '}
                              {s.viewers} / 共 {s.total} 号）
                            </option>
                          );
                        })}
                      </select>
                      <div className="flex items-center gap-1.5">
                        <span className="text-[11px] text-slate-500 whitespace-nowrap">写入流</span>
                        <input
                          type="number"
                          min={0}
                          max={effWriteCap}
                          value={manualVal}
                          onChange={(e) =>
                            setDedupeOpts({
                              ...dedupeOpts,
                              concurrency: Math.max(0, Number(e.target.value) || 0),
                            })
                          }
                          title={`0 = 自动（当前自动 ${autoWrite} 流）；推荐上限 ${recWriteCap} 流`}
                          className={`${inputCls} w-20 font-mono text-xs`}
                        />
                      </div>
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                      <span
                        className={
                          dedupeWriteBlocked
                            ? 'text-amber-700 dark:text-amber-300 font-medium'
                            : 'text-emerald-700 dark:text-emerald-300'
                        }
                      >
                        {writeSourceDesc}
                      </span>
                      <span className="text-slate-400">
                        填 0 = 自动 {autoWrite} 流 · 推荐上限 {recWriteCap} 流（{formatPerAccountLoad(manualVal > 0 ? Math.min(manualVal, effWriteCap) : autoWrite, effN)}）
                      </span>
                    </div>
                    <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
                      <label className="inline-flex items-center gap-1.5 cursor-pointer select-none text-slate-600 dark:text-zinc-300">
                        <input
                          type="checkbox"
                          checked={allowOver}
                          onChange={(e) =>
                            setDedupeOpts({ ...dedupeOpts, allow_over_cap: e.target.checked })
                          }
                          className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                        />
                        允许超过推荐上限（最高 {hardWriteCap} 流）
                      </label>
                    </div>
                    {(allowOver || manualVal > recWriteCap) && (
                      <div className="text-[11px] text-amber-700 dark:text-amber-300">
                        提示：实测 Google 共享盘写锁上限约 7.5 次/s（对应约 12 写入流），高于推荐上限 {recWriteCap} 流后收益极小且更易触发写冲突或退避。
                      </div>
                    )}
                  </div>
                );
              })()}
            </FormRow>

            {dedupeReport && (
              <div className="space-y-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-3">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-slate-900 dark:text-zinc-100">
                    {dedupeReport.dry_run ? '预览演练报告 (Dry-Run)' : '真实执行结果报告'}
                  </span>
                  <span className="font-mono text-[11px] text-slate-400">
                    耗时 {dedupeReport.duration_ms}ms · 剩余重名组 {dedupeReport.remaining_duplicate_groups}
                  </span>
                </div>

                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">合并目录 / 移子项</div>
                    <div className="font-mono font-semibold text-blue-600">
                      {dedupeReport.dirs_merged} / {dedupeReport.children_moved}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">回收重复目录 / 一致文件</div>
                    <div className="font-mono font-semibold text-emerald-600">
                      {dedupeReport.duplicate_dirs_trashed} / {dedupeReport.identical_files_trashed}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">差异冲突 (回收/改名/跳过)</div>
                    <div className="font-mono font-semibold text-rose-600">
                      {dedupeReport.mismatch_files_trashed} / {dedupeReport.mismatch_files_renamed} /{' '}
                      {dedupeReport.mismatch_groups_skipped}
                    </div>
                  </div>
                  <div className="rounded bg-slate-50 dark:bg-zinc-800/70 px-2.5 py-1.5">
                    <div className="text-[11px] text-slate-500">回收 0B文件 / 空目录</div>
                    <div className="font-mono font-semibold text-amber-600">
                      {dedupeReport.zero_byte_files_trashed} / {dedupeReport.empty_dirs_trashed}
                    </div>
                  </div>
                </div>

                {dedupeReport.errors.length > 0 && (
                  <div className="rounded border border-rose-200 dark:border-rose-900 bg-rose-50 dark:bg-rose-950/40 p-2 text-[11px] text-rose-700 dark:text-rose-300 space-y-1 max-h-28 overflow-y-auto">
                    {dedupeReport.errors.map((err, idx) => (
                      <div key={idx}>• {err}</div>
                    ))}
                  </div>
                )}

                <div className="max-h-56 overflow-y-auto rounded border border-slate-200 dark:border-zinc-800">
                  {dedupeReport.actions.length === 0 ? (
                    <div className="py-6 text-center text-xs text-slate-400">
                      当前范围和选项下无需执行任何整合操作
                    </div>
                  ) : (
                    <table className="w-full border-collapse text-xs">
                      <tbody>
                        {dedupeReport.actions.map((act, idx) => {
                          const tagMap: Record<string, { label: string; cls: string }> = {
                            merge_dir: { label: '合并目录', cls: 'bg-blue-50 text-blue-700' },
                            move_child: { label: '移动子项', cls: 'bg-sky-50 text-sky-700' },
                            trash_dup_dir: { label: '回收空壳', cls: 'bg-indigo-50 text-indigo-700' },
                            trash_identical_file: {
                              label: '去重文件',
                              cls: 'bg-emerald-50 text-emerald-700',
                            },
                            trash_older_file: {
                              label: '回收旧份',
                              cls: 'bg-rose-50 text-rose-700',
                            },
                            trash_smaller_file: {
                              label: '回收小份',
                              cls: 'bg-rose-50 text-rose-700',
                            },
                            rename_conflict_file: {
                              label: '改名共存',
                              cls: 'bg-purple-50 text-purple-700',
                            },
                            skip_mismatch: {
                              label: '冲突跳过',
                              cls: 'bg-amber-50 text-amber-700',
                            },
                            trash_zero_file: {
                              label: '清理0B',
                              cls: 'bg-orange-50 text-orange-700',
                            },
                            trash_empty_dir: {
                              label: '清理空目录',
                              cls: 'bg-slate-100 text-slate-700',
                            },
                          };
                          const t = tagMap[act.kind] || {
                            label: act.kind,
                            cls: 'bg-slate-100 text-slate-700',
                          };
                          return (
                            <tr
                              key={idx}
                              className="border-b border-slate-100 dark:border-zinc-800 last:border-b-0"
                            >
                              <td className="px-2 py-1.5 whitespace-nowrap">
                                <span className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${t.cls}`}>
                                  {t.label}
                                </span>
                              </td>
                              <td className="px-2 py-1.5 font-mono text-[11px] text-slate-700 dark:text-zinc-200 break-all">
                                {act.path}
                              </td>
                              <td className="px-2 py-1.5 text-[11px] text-slate-500">
                                {act.detail}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  )}
                </div>
              </div>
            )}
          </div>
        </Modal>
        );
      })()}
    </>
  );
}
