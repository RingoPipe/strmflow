import { useMemo, useRef } from 'react';
import { AlertTriangle, Eye, Loader2, Play, Square } from 'lucide-react';
import type { SizeMismatchPolicy } from '../../types/drives';
import { StreamPolicyField } from '../stream-policy/StreamPolicyFieldView';
import { FieldInput, FormRow, Switch } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { DriveDedupeReportCard } from './DriveDedupeReportCard';
import { resolveDedupeWriteAccess } from './dedupeWriteAccess';
import type { DriveTreeController } from './useDriveTree';

const SIZE_MISMATCH_OPTIONS: ReadonlyArray<{
  value: SizeMismatchPolicy;
  title: string;
  desc: string;
}> = [
  {
    value: 'smart_by_type',
    title: '按文件类型保留（推荐）',
    desc: 'NFO/海报/字幕留最新且正常(非0B)，视频留体积最大',
  },
  {
    value: 'keep_newest_valid',
    title: '保留最新且正常（非 0B）',
    desc: '排除 0B 后按修改时间最新保留，同时间取体积较大',
  },
  {
    value: 'keep_largest',
    title: '保留最大份',
    desc: '保留体积最大的一份，其余移入回收站',
  },
  {
    value: 'rename_keep_all',
    title: '改名全部保留',
    desc: '最大份保持原名，其余自动重命名共存',
  },
  {
    value: 'skip',
    title: '跳过，暂不处理',
    desc: '不做修改，仅在结果中列出时间与体积差异',
  },
];

export function DriveDedupeModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    dupDriveId,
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

  const dupDrv = useMemo(
    () => (showDedupeModal ? drives.find((d) => d.drive_id === dupDriveId) : undefined),
    [showDedupeModal, drives, dupDriveId]
  );

  const writeAccess = useMemo(
    () =>
      showDedupeModal
        ? resolveDedupeWriteAccess({
            dupDriveId,
            dupDrv,
            writePoolId: dedupeOpts.write_pool_id,
            accounts,
            pools,
            accountDriveRoles,
          })
        : null,
    [
      showDedupeModal,
      dupDriveId,
      dupDrv,
      dedupeOpts.write_pool_id,
      accounts,
      pools,
      accountDriveRoles,
    ]
  );

  const poolOptionSummaries = useMemo(
    () =>
      showDedupeModal && writeAccess
        ? pools.map((pool) => ({
            pool,
            summary: writeAccess.summarizePool(pool),
          }))
        : [],
    [showDedupeModal, pools, writeAccess]
  );

  const lastSnapshotRef = useRef<{
    dupDrv: typeof dupDrv;
    writeAccess: NonNullable<typeof writeAccess>;
    poolOptionSummaries: typeof poolOptionSummaries;
  } | null>(null);
  if (showDedupeModal && writeAccess) {
    lastSnapshotRef.current = { dupDrv, writeAccess, poolOptionSummaries };
  }
  const snapshot =
    showDedupeModal && writeAccess
      ? { dupDrv, writeAccess, poolOptionSummaries }
      : lastSnapshotRef.current;

  if (!snapshot) return null;

  const {
    dupDrv: activeDupDrv,
    writeAccess: activeWriteAccess,
    poolOptionSummaries: activePoolOptionSummaries,
  } = snapshot;
  const { effectiveWritableCount, writeSourceDesc, dedupeWriteBlocked } = activeWriteAccess;

  const activeDedupeJob = activeJobs.find(
    (j) => j.kind === 'drive_dedupe' && j.target_id === dupDriveId
  );
  const dedupeJobPct =
    activeDedupeJob && typeof activeDedupeJob.total === 'number' && activeDedupeJob.total > 0
      ? Math.min(99, Math.round((activeDedupeJob.processed / activeDedupeJob.total) * 100))
      : null;

  return (
    <Modal
      open={showDedupeModal && Boolean(writeAccess)}
      title="一键整合（合并同名目录 / 去重 / 清理空项）"
      widthCls="max-w-3xl"
      onClose={() => setShowDedupeModal(false)}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[11px] text-ink-muted">
            {activeDedupeJob ? (
              <span className="inline-flex items-center gap-1.5 text-ink-info font-medium">
                <Loader2 className="h-3 w-3 animate-spin shrink-0" />
                后台整合执行中{dedupeJobPct !== null ? `（${dedupeJobPct}%）` : ''}
                ，可随时关闭本弹窗
              </span>
            ) : dedupeWriteBlocked ? (
              <>
                <span
                  title={writeSourceDesc}
                  className="inline-flex items-center gap-1 rounded-full border border-border-warning bg-surface-warning/80 px-2 py-0.5 text-ink-warning font-medium"
                >
                  <AlertTriangle className="h-3 w-3 shrink-0" />
                  无可用可写账号 · 仅预览
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setShowDedupeModal(false);
                    if (activeDupDrv) openEditDriveModal(activeDupDrv);
                  }}
                  className="text-ink-info hover:underline font-medium"
                >
                  换绑读写账号
                </button>
              </>
            ) : !dedupeReport || !dedupeReport.dry_run ? (
              <span className="text-ink-info">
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
              {activeDedupeJob ? '后台执行中' : runningDedupe ? '启动中...' : '确认执行整合'}
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-3">
        {activeDedupeJob && (
          <div className="rounded-lg border border-border-info bg-surface-info p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="flex items-center gap-2 min-w-0">
              <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-info shrink-0" />
              <div className="min-w-0">
                <div className="font-medium text-ink-info truncate">
                  {activeDedupeJob.phase || '正在后台执行一键整合去重...'}
                </div>
                <div className="text-[11px] text-ink-info">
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
                className="inline-flex items-center gap-1 rounded border border-border-danger bg-surface-danger px-2 py-1 text-[11px] font-medium text-ink-danger hover:bg-surface-danger-hover transition-colors shrink-0"
              >
                <Square className="h-2.5 w-2.5" /> 停止任务
              </button>
            )}
          </div>
        )}
        <FormRow label="限定目录前缀（可选）" tip="留空整理整盘，或填写指定子目录路径">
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

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 rounded-lg border border-border-default bg-surface-subtle/60 p-3">
          <div className="flex items-center justify-between gap-2">
            <div>
              <div className="text-xs font-medium text-slate-800 dark:text-zinc-200">
                合并同名文件夹
              </div>
              <div className="text-[11px] text-ink-muted">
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
              <div className="text-[11px] text-ink-muted">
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
              <div className="text-[11px] text-ink-muted">自动跳过 Google Docs 和快捷方式</div>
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
              <div className="text-[11px] text-ink-muted">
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
          tip="先排除 0B 空文件，再按策略保留正常文件"
          group
        >
          <ToggleButtonGroup
            ariaLabel="同名但内容或大小不同文件的处理方式"
            className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2"
          >
            {SIZE_MISMATCH_OPTIONS.map((opt) => {
              const active = dedupeOpts.size_mismatch_policy === opt.value;
              return (
                <ToggleButton
                  key={opt.value}
                  pressed={active}
                  onClick={() => {
                    setDedupeReport(null);
                    setDedupeOpts({ ...dedupeOpts, size_mismatch_policy: opt.value });
                  }}
                  className={`text-left rounded-lg border px-3 py-2 transition-colors ${
                    active
                      ? 'border-ink-primary bg-surface-subtle sf-row-selected'
                      : 'border-border-default hover:border-slate-300'
                  }`}
                >
                  <div className="text-xs font-semibold text-slate-900 dark:text-zinc-100">
                    {opt.title}
                  </div>
                  <div className="mt-0.5 text-[11px] text-ink-secondary">{opt.desc}</div>
                </ToggleButton>
              );
            })}
          </ToggleButtonGroup>
        </FormRow>

        <StreamPolicyField
          mode="dedupe_write"
          label="写入流载体与流数"
          tip="选择写入号池并设定并发，需内容管理员权限"
          writableCount={effectiveWritableCount}
          concurrency={dedupeOpts.concurrency ?? 0}
          allowOverCap={Boolean(dedupeOpts.allow_over_cap)}
          writeSourceDesc={writeSourceDesc}
          writeBlocked={dedupeWriteBlocked}
          poolSelector={
            <select
              aria-label="选择写入流载体号池"
              value={dedupeOpts.write_pool_id || ''}
              onChange={(e) => {
                setDedupeReport(null);
                setDedupeOpts({ ...dedupeOpts, write_pool_id: e.target.value });
              }}
              className={selectCls}
            >
              <option value="">自动选择（优先绑定池内可写内容管理员，否则主账号）</option>
              {activePoolOptionSummaries.map(({ pool: p, summary: s }) => (
                <option key={p.id} value={p.id}>
                  {p.name}（可写 {s.writableReady} / 内容管理员 {s.contentMgrs} / 查看者 {s.viewers}{' '}
                  / 共 {s.total} 号）
                </option>
              ))}
            </select>
          }
          onConcurrencyChange={(next) =>
            setDedupeOpts({
              ...dedupeOpts,
              concurrency: next,
            })
          }
          onAllowOverCapChange={(next) =>
            setDedupeOpts({
              ...dedupeOpts,
              allow_over_cap: next,
            })
          }
        />

        {dedupeReport && <DriveDedupeReportCard report={dedupeReport} />}
      </div>
    </Modal>
  );
}
