import { FileContextMenu } from './FileContextMenu';
import { FilePaneModals } from './FilePaneModals';
import { FilePaneTable } from './FilePaneTable';
import { FilePaneToolbar } from './FilePaneToolbar';
import type { FilePaneProps } from './fileManagerTypes';
import { useFilePane } from './useFilePane';

export function FilePaneView(props: FilePaneProps) {
  const ctrl = useFilePane(props);

  return (
    <div
      onMouseDown={ctrl.onActivatePane}
      className={`relative flex flex-col rounded-lg border bg-white dark:bg-zinc-900 shadow-sm overflow-hidden min-w-0 transition-colors ${
        ctrl.dropHighlight?.targetKey === '__pane__'
          ? ctrl.dropHighlight.forbidden
            ? 'border-amber-400 ring-2 ring-amber-400/40'
            : 'border-blue-500 ring-2 ring-blue-500/30'
          : ctrl.isActivePane && ctrl.paneLabel
            ? 'border-blue-400/70 dark:border-blue-600/60'
            : 'border-slate-200/90 dark:border-zinc-800'
      }`}
    >
      <FilePaneToolbar ctrl={ctrl} />
      <FilePaneTable ctrl={ctrl} />
      <FileContextMenu ctrl={ctrl} />
      <FilePaneModals ctrl={ctrl} />
    </div>
  );
}
