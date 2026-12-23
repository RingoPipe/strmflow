import { ToggleButton, ToggleButtonGroup } from '../../../ui/ToggleButtonGroup';
import type { SyncPresetKey } from '../useSyncCloudModal';

export function SyncCloudPresetSelector({
  activePreset,
  hasDriveTasks,
  onSelectPreset,
}: {
  activePreset: SyncPresetKey;
  hasDriveTasks: boolean;
  onSelectPreset: (preset: SyncPresetKey) => void;
}) {
  const presetCards: { key: SyncPresetKey; title: string; desc: string; disabled?: boolean }[] = [
    {
      key: 'task',
      title: '复用任务配置',
      desc: hasDriveTasks ? '加载所选同步任务的完整参数' : '当前网盘暂无同步任务',
      disabled: !hasDriveTasks,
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
    <div>
      <div className="text-xs font-medium text-ink-muted mb-2">
        快速选择同步预设（下方所有参数均可继续微调）
      </div>
      <ToggleButtonGroup
        ariaLabel="快速选择同步预设"
        className="grid grid-cols-2 lg:grid-cols-4 gap-2"
      >
        {presetCards.map((p) => {
          const active = activePreset === p.key;
          return (
            <ToggleButton
              key={p.key}
              pressed={active}
              disabled={p.disabled}
              onClick={() => onSelectPreset(p.key)}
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
  );
}
