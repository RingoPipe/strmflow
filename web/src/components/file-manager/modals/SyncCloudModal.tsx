import { FolderSync, Loader2, Play } from 'lucide-react';
import type { MetaConflictPolicy, MetaDownloadSource } from '../../../types/config';
import type { FmEntry } from '../../../types/filemanager';
import type { SyncTask } from '../../../types/tasks';
import { FieldInput, FieldSelect, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { SyncCloudAdvancedSection } from './SyncCloudAdvancedSection';
import { type SyncPresetKey, useSyncCloudModal } from './useSyncCloudModal';

export function SyncCloudModal({
  open = true,
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onClose,
  onDone,
}: {
  open?: boolean;
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onClose: () => void;
  onDone?: () => void;
}) {
  const {
    driveTasks,
    state,
    isDirty,
    setField,
    toggleAdvanced,
    applyPreset,
    handleTaskSelect,
    runSync,
  } = useSyncCloudModal({
    driveId,
    selectedItems,
    tasks,
    defaultOutputDir,
    onDone,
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
      desc: '跳过元数据，仅生成或更新 STRM',
    },
    {
      key: 'force_overwrite',
      title: '云端覆盖强刷',
      desc: '覆盖 STRM 与本地元数据，并刷 Rclone/Emby',
    },
  ];

  return (
    <Modal
      open={open}
      title={`同步到本地（已选 ${selectedItems.length} 项）`}
      widthCls="max-w-3xl"
      dirty={isDirty && !state.running}
      onClose={onClose}
      footer={({ requestClose }) => (
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            可先点「预演」核对将生成的 STRM 与元数据变动，再执行落盘。
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={state.running ? onClose : requestClose}
              className={btnSecondaryCls}
            >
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
      )}
    >
      <div className="space-y-4">
        <div>
          <div className="text-xs font-medium text-ink-muted mb-2">
            快速选择同步预设（下方所有参数均可继续微调）
          </div>
          <ToggleButtonGroup
            ariaLabel="快速选择同步预设"
            className="grid grid-cols-2 lg:grid-cols-4 gap-2"
          >
            {presetCards.map((p) => {
              const active = state.preset === p.key;
              return (
                <ToggleButton
                  key={p.key}
                  pressed={active}
                  disabled={p.disabled}
                  onClick={() => applyPreset(p.key)}
                  className={`rounded-lg border p-2.5 text-left transition-all disabled:opacity-40 disabled:cursor-not-allowed ${
                    active
                      ? 'border-ink-primary bg-surface-subtle'
                      : 'border-border-default bg-surface-card hover:border-border-strong'
                  }`}
                >
                  <div
                    className={`text-xs font-semibold ${
                      active ? 'text-ink-primary' : 'text-slate-800 dark:text-zinc-200'
                    }`}
                  >
                    {p.title}
                  </div>
                  <div className="text-[11px] text-ink-muted mt-0.5 leading-snug">{p.desc}</div>
                </ToggleButton>
              );
            })}
          </ToggleButtonGroup>
        </div>

        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg border border-border-subtle bg-surface-subtle/70 p-3.5">
          <FormField label="关联同步任务">
            <FieldSelect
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
            </FieldSelect>
          </FormField>
          <FormField
            label={`生成到哪个本地目录${state.taskId ? '（留空沿用任务输出目录）' : '（必填）'}`}
          >
            <FieldInput
              value={state.outputDir}
              onChange={(e) => setField('outputDir', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空自动写入任务输出目录，填路径则改输出到该处'
                  : '/Media/strm/自定义目录'
              }
              className={`${inputCls} font-mono`}
            />
          </FormField>
          <FormField
            label={`写入 .strm 内的挂载路径前缀${state.taskId ? '（留空自动按任务映射计算）' : ''}`}
          >
            <FieldInput
              value={state.localMountRoot}
              onChange={(e) => setField('localMountRoot', e.target.value)}
              placeholder={
                state.taskId
                  ? '留空沿用任务映射路径（如 /Media/cloud/my-drive/动漫）'
                  : '/Media/cloud/my-drive'
              }
              className={`${inputCls} font-mono`}
            />
          </FormField>
          <div className="flex flex-wrap items-end gap-4 pb-1.5">
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyEmby}
                onChange={(e) => setField('notifyEmby', e.target.checked)}
                className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
              />
              同步后刷 Emby
            </label>
            <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.notifyRclone}
                onChange={(e) => setField('notifyRclone', e.target.checked)}
                className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
              />
              同步后刷 Rclone
            </label>
          </div>
        </div>

        <div className="rounded-lg border border-border-subtle p-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="text-xs font-semibold text-slate-800 dark:text-zinc-200">
              元数据处理策略（NFO / 海报 / 字幕）
            </div>
            <label className="inline-flex items-center gap-2 text-xs font-medium text-slate-700 dark:text-zinc-300 cursor-pointer">
              <input
                type="checkbox"
                checked={state.downloadMeta}
                onChange={(e) => setField('downloadMeta', e.target.checked)}
                className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
              />
              启用元数据同步
            </label>
          </div>

          {state.downloadMeta && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
              <FormField label="本地与云端冲突策略">
                <FieldSelect
                  value={state.conflictPolicy}
                  onChange={(e) => setField('conflictPolicy', e.target.value as MetaConflictPolicy)}
                  className={selectCls}
                >
                  <option value="keep_local">保留本地（仅补全本地缺失项）</option>
                  <option value="cloud_overwrite">云端覆盖本地（以网盘最新版本为准）</option>
                  <option value="newer_wins">按修改时间较新者胜出</option>
                  <option value="local_upload">本地覆盖回传云端（需账号非只读）</option>
                </FieldSelect>
              </FormField>
              <FormField label="元数据下载来源">
                <FieldSelect
                  value={state.metaSource}
                  onChange={(e) => setField('metaSource', e.target.value as MetaDownloadSource)}
                  className={selectCls}
                >
                  <option value="drive_api">Google Drive API 直下（支持多 SA 并发）</option>
                  <option value="local_mount">本地挂载目录拷贝（省 API 配额）</option>
                </FieldSelect>
              </FormField>
              {state.metaSource === 'drive_api' && (
                <FormField label="元数据 API 并发数" className="sm:col-span-2">
                  <div className="flex flex-wrap items-center gap-2.5">
                    <FieldInput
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
                </FormField>
              )}
              <FormField
                label="元数据扩展名"
                className={
                  state.conflictPolicy === 'local_upload' || state.conflictPolicy === 'newer_wins'
                    ? ''
                    : 'sm:col-span-2'
                }
              >
                <FieldInput
                  value={state.metaExts}
                  onChange={(e) => setField('metaExts', e.target.value)}
                  className={`${inputCls} font-mono text-xs`}
                />
              </FormField>
              {(state.conflictPolicy === 'local_upload' ||
                state.conflictPolicy === 'newer_wins') && (
                <FormField label="允许回传云端白名单">
                  <FieldInput
                    value={state.uploadWhitelist}
                    onChange={(e) => setField('uploadWhitelist', e.target.value)}
                    className={`${inputCls} font-mono text-xs`}
                  />
                </FormField>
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
