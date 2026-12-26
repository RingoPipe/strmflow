import { FolderPlus } from 'lucide-react';
import { btnPrimaryCls, inputCls } from '../../ui/styles';

export interface StudioSaveAsBarProps {
  templateName: string;
  isEditing: boolean;
  disabled: boolean;
  onNameChange: (name: string) => void;
  onSaveNamed: () => void;
}

export function StudioSaveAsBar({
  templateName,
  isEditing,
  disabled,
  onNameChange,
  onSaveNamed,
}: StudioSaveAsBarProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border-subtle bg-surface-subtle/60 px-4 py-2 sm:px-5">
      <label className="flex flex-1 min-w-[200px] items-center gap-2 text-xs text-ink-secondary">
        <FolderPlus className="h-3.5 w-3.5 text-ink-success shrink-0" aria-hidden="true" />
        <span className="whitespace-nowrap font-medium">模板名称</span>
        <input
          type="text"
          aria-label="自定义模板名称"
          value={templateName}
          onChange={(e) => onNameChange(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !disabled) {
              e.preventDefault();
              onSaveNamed();
            }
          }}
          placeholder="例如：我的 4K 追番画报"
          className={`${inputCls} lg:h-7 lg:text-xs max-w-xs`}
        />
      </label>
      <button type="button" disabled={disabled} onClick={onSaveNamed} className={btnPrimaryCls}>
        {isEditing ? '更新并应用此模板' : '保存为我的模板并应用'}
      </button>
    </div>
  );
}
