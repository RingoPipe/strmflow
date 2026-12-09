import { FolderSync, Loader2, Play } from 'lucide-react';
import type { FmEntry, MetaConflictPolicy, MetaDownloadSource, SyncTask } from '../../../types';
import { Modal, btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../UiPrimitives';
import { SyncCloudAdvancedSection } from './SyncCloudAdvancedSection';
import { type SyncPresetKey, useSyncCloudModal } from './useSyncCloudModal';

export function SyncCloudModal({
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onClose,
  onDone,
  notify,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const { driveTasks, state, setField, toggleAdvanced, applyPreset, handleTaskSelect, runSync } =
    useSyncCloudModal({
      driveId,
      selectedItems,
      tasks,
      defaultOutputDir,
      onDone,
      notify,
    });

  const presetCards: { key: SyncPresetKey; title: string; desc: string; disabled?: boolean }[] = [
    {
      key: 'task',
      title: '复用任务配置',
      desc: driveTasks.length > 0 ? '加载所选同步任务的完整参数' : '当前网盘暂无同步任务',
      disabled: driveTasks.length === 0,
    },
    {
      key: 'standard',
      title: '标准媒体库',
      desc: 'STRM + 补全缺失元数据（冲突保留本地）',
    },
    {
      key: 'strm_only',
      title: '仅同步 STRM',
      desc: '跳过元数据，极速生成/更新 STRM',
    },
    {
      key: 'force_overwrite',
      title: '云端覆盖强刷',
      desc: '覆盖 STRM 与本地元数据，并刷 Rclone/Emby',
    },
  ];

  return (
    <Modal
      title={`同步到本地（已选 ${selectedItems.length} 项）`}
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            可先点「预演」核对将生成的 STRM 与元数据变动，再执行落盘。
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button type="button" onClick={onClose} className={btnSecondaryCls}>
              {state.running ? '后台运行并关闭' : '关闭'}
            </button>
            <button
              type="button"
              disabled={state.running || (!state.taskId && !state.outputDir.trim())}
              onClick={() => void runSync(true)}
              className={btnSecondaryCls}
            >
              {state.running ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Play className="h-3.5 w-3.5" />
              )}
              先预演 (Dry-Run)
            </button>
            <button
              type="button"
              disabled={state.running || (!state.taskId && !state.outputDir.trim())}
              onClick={() => void runSync(false)}
              className={btnPrimaryCls}
            >
              {state.running ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <FolderSync className="h-3.5 w-3.5" />
              )}
              开始同步
            </button>
          </div>
        </div>
      }
    >
      <div className="space-y-4">
        {/* Preset Selector */}
        <div>
          <div className="text-xs font-medium text-slate-600 dark:text-zinc-400 mb-2">
            快速选择同步预设（下方所有参数均可继续微调）
          </div>
          <div className="grid grid-cols-2 lg:grid-cols-4 gap-2">
            {presetCards.map((p) => {
              const active = state.preset === p.key;
              return (
                <button
                  key={p.key}
                  type="button"
                  disabled={p.disabled}
                  onClick={() => applyPreset(p.key)}
                  className={`rounded-lg border p-2.5 text-left transition-all disabled:opacity-40 disabled:cursor-not-allowed ${
                    active
                      ? 'border-blue-500 bg-blue-50/70 dark:bg-blue-950/35 ring-1 ring-blue-500/30'
                      : 'border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 hover:border-slate-300 dark:hover:border-zinc-700'
                  }`}
                >
                  <div
                    className={`text-xs font-semibold ${
                      active
                        ? 'text-blue-700 dark:text-blue-300'
                        : 'text-slate-800 dark:text-zinc-200'
                    }`}
                  >
                    {p.title}
                  </div>
                  <div className="text-[11px] text-ink-muted mt-0.5 leading-snug">{p.desc}</div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Target & Task Scope */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/60 p-3.5">
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              关联同步任务
            </label>
            <select
              value={state.taskId}
              onChange={(e) => handleTaskSelect(e.target.value)}
              className={selectCls}
            >
              <option value="">-- 不关联任务，使用自定义参数 --</option>
              {driveTasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name} → {t.strm_output_dir}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              生成到哪个本地目录{state.taskId ? '（留空沿用任务输出目录）' : '（必填）'}
            </label>
            <input
              value={state.outputDir}
              onChange={(e) => setField('outputDir', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空自动写入任务输出目录，填路径则改输出到该处'
                  : '/Media/strm/自定义目录'
              }
              className={`${inputCls} font-mono`}
            />
          </div>
          <div>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
              写入 .strm 内的挂载路径前缀{state.taskId ? '（留空自动按任务映射计算）' : ''}
            </label>
            <input
              value={state.localMountRoot}
              onChange={(e) => setField('localMountRoot', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空沿用任务映射路径（如 /Media/cloud/my-drive/动漫）'
                  : '/Media/cloud/my-drive'
              }
              className={`${inputCls} font-mono`}
            />
          </div>
          <div className="flex flex-wrap items-end gap-4 pb-1.5">
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyEmby}
                onChange={(e) => setField('notifyEmby', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Emby
            </label>
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyRclone}
                onChange={(e) => setField('notifyRclone', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              同步后刷 Rclone
            </label>
          </div>
        </div>

        {/* Metadata Handling Strategy */}
        <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 p-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-xs font-semibold text-slate-800 dark:text-zinc-200">
              元数据处理策略（NFO / 海报 / 字幕）
            </div>
            <label className="inline-flex items-center gap-2 text-xs font-medium text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.downloadMeta}
                onChange={(e) => setField('downloadMeta', e.target.checked)}
                className="rounded border-slate-300 text-blue-600"
              />
              启用元数据同步
            </label>
          </div>

          {state.downloadMeta && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  本地与云端冲突策略
                </label>
                <select
                  value={state.conflictPolicy}
                  onChange={(e) => setField('conflictPolicy', e.target.value as MetaConflictPolicy)}
                  className={selectCls}
                >
                  <option value="keep_local">保留本地（仅补全本地缺失项）</option>
                  <option value="cloud_overwrite">云端覆盖本地（以网盘最新版本为准）</option>
                  <option value="newer_wins">按修改时间较新者胜出</option>
                  <option value="local_upload">本地覆盖回传云端（需账号非只读）</option>
                </select>
              </div>
              <div>
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据下载来源
                </label>
                <select
                  value={state.metaSource}
                  onChange={(e) => setField('metaSource', e.target.value as MetaDownloadSource)}
                  className={selectCls}
                >
                  <option value="drive_api">Google Drive API 直下（支持多 SA 并发）</option>
                  <option value="local_mount">本地挂载目录拷贝（省 API 配额）</option>
                </select>
              </div>
              {state.metaSource === 'drive_api' && (
                <div className="sm:col-span-2">
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    元数据 API 并发数
                  </label>
                  <div className="flex flex-wrap items-center gap-2.5">
                    <input
                      type="number"
                      min={1}
                      value={state.concurrency}
                      onChange={(e) =>
                        setField('concurrency', Math.max(1, Number(e.target.value) || 1))
                      }
                      className={`${inputCls} w-28 font-mono text-xs`}
                    />
                    <span className="text-[11px] text-ink-muted">自动调度绑定 SA 号池并发拉取</span>
                  </div>
                </div>
              )}
              <div
                className={
                  state.conflictPolicy === 'local_upload' || state.conflictPolicy === 'newer_wins'
                    ? ''
                    : 'sm:col-span-2'
                }
              >
                <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                  元数据扩展名
                </label>
                <input
                  value={state.metaExts}
                  onChange={(e) => setField('metaExts', e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              {(state.conflictPolicy === 'local_upload' ||
                state.conflictPolicy === 'newer_wins') && (
                <div>
                  <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1">
                    允许回传云端白名单
                  </label>
                  <input
                    value={state.uploadWhitelist}
                    onChange={(e) => setField('uploadWhitelist', e.target.value)}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </div>
              )}
            </div>
          )}
        </div>

        <SyncCloudAdvancedSection
          state={state}
          setField={setField}
          toggleAdvanced={toggleAdvanced}
        />
      </div>
    </Modal>
  );
}
