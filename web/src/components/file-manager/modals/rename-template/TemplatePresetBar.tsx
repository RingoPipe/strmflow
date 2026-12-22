import type { FmRenameTemplateToken } from '../../../../types/filemanager';
import { RENAME_TEMPLATE_PRESETS } from '../renameTemplateHelpers';

export function TemplatePresetBar({
  onApplyPreset,
}: {
  onApplyPreset: (tokens: FmRenameTemplateToken[]) => void;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="text-[11px] font-medium text-ink-muted mr-1">快捷预设:</span>
        {RENAME_TEMPLATE_PRESETS.map((preset) => (
          <button
            key={preset.id}
            type="button"
            onClick={() => onApplyPreset(preset.tokens.map((t) => ({ ...t })))}
            className="inline-flex items-center justify-center rounded-md border border-border-default bg-surface-elevated px-2.5 py-1 text-xs font-medium text-ink-secondary hover:border-border-strong hover:text-ink-primary transition-colors max-lg:min-h-[44px] max-lg:min-w-[44px]"
          >
            {preset.label}
          </button>
        ))}
      </div>
      <span className="text-[11px] text-ink-muted">
        实线=必填 · 虚线=空值时自动省略连接符 · 可拖拽或点击调整
      </span>
    </div>
  );
}
