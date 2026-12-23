import type { LocalOrganizeOptionKey, LocalOrganizeOptions } from './useLocalOrganizeModal';

const ORGANIZE_OPTION_ITEMS: ReadonlyArray<{
  key: LocalOrganizeOptionKey;
  label: string;
}> = [
  { key: 'cleanEmptyDirs', label: '清理空目录' },
  {
    key: 'cleanOrphanMetas',
    label: '清理孤儿元数据（自动保护剧根 tvshow.nfo / poster.jpg）',
  },
  { key: 'cleanZeroFiles', label: '清理 0 字节残缺文件' },
];

export function LocalOrganizeOptionsBar({
  options,
  executing,
  onOptionChange,
}: {
  options: LocalOrganizeOptions;
  executing: boolean;
  onOptionChange: (key: LocalOrganizeOptionKey, checked: boolean) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-5 rounded-lg border border-border-subtle bg-surface-subtle/60 px-4 py-3">
      {ORGANIZE_OPTION_ITEMS.map(({ key, label }) => (
        <label
          key={key}
          className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer"
        >
          <input
            type="checkbox"
            checked={options[key]}
            disabled={executing}
            onChange={(e) => onOptionChange(key, e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          {label}
        </label>
      ))}
    </div>
  );
}
