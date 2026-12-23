import type { FmEntry } from '../../../types/filemanager';
import { PathDisplay } from '../../ui/PathDisplay';
import { EntryIcon } from '../EntryIcon';

interface FilePaneRowNameCellProps {
  entry: FmEntry;
  checked: boolean;
  showGlobalPath: boolean;
}

export function FilePaneRowNameCell({ entry, checked, showGlobalPath }: FilePaneRowNameCellProps) {
  return (
    <td className="px-2 py-2 align-middle min-w-0 overflow-hidden">
      <div className="flex items-start gap-2 text-left min-w-0 w-full">
        <span className="mt-0.5 shrink-0" aria-hidden="true">
          <EntryIcon kind={entry.media_kind} isDir={entry.is_dir} />
        </span>
        <span className="min-w-0 flex-1 overflow-hidden">
          <span className="block min-w-0">
            <PathDisplay
              value={entry.name}
              mono={false}
              pinOnClick={false}
              className={`font-medium transition-colors ${
                checked
                  ? 'text-ink-primary'
                  : 'text-ink-primary/90 group-hover/row:text-ink-primary'
              }`}
            />
          </span>
          {showGlobalPath && (
            <span className="block min-w-0">
              <PathDisplay
                value={entry.path}
                stopPropagation
                className="text-[11px] text-ink-muted"
              />
            </span>
          )}
          {!showGlobalPath && entry.strm_target && (
            <span className="block min-w-0">
              <PathDisplay
                value={entry.strm_target}
                prefix="→ "
                stopPropagation
                className="text-[11px] text-ink-success"
              />
            </span>
          )}
        </span>
      </div>
    </td>
  );
}
