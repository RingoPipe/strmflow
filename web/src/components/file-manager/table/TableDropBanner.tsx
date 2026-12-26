import { useFilePaneDnd } from '../context/filePaneContext';

export function TableDropBanner() {
  const { dropHighlight } = useFilePaneDnd();

  if (!dropHighlight) {
    return null;
  }

  return (
    <div
      role="status"
      aria-live="polite"
      className={`pointer-events-none absolute top-0 inset-x-0 z-20 px-3.5 py-1.5 text-xs font-medium shadow-sm flex items-center justify-between gap-2 ${
        dropHighlight.forbidden
          ? 'bg-surface-warning-solid text-white'
          : 'bg-surface-info-solid text-white'
      }`}
    >
      <span className="truncate">{dropHighlight.label}</span>
    </div>
  );
}
