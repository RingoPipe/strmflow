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
      className={`relative flex flex-col rounded-xl border surface-card overflow-hidden min-w-0 transition-all duration-200 ${
        ctrl.dropHighlight?.targetKey === '__pane__'
          ? ctrl.dropHighlight.forbidden
            ? 'border-amber-400 ring-2 ring-amber-400/40'
            : 'border-blue-500 ring-2 ring-blue-500/30'
          : ctrl.isActivePane && ctrl.paneLabel
            ? 'border-blue-400/75 dark:border-blue-500/60 shadow-card-hover'
            : 'border-slate-200/85 dark:border-zinc-800/90'
      }`}
    >
      <FilePaneToolbar ctrl={ctrl} />
      <FilePaneTable ctrl={ctrl} />
      <FileContextMenu ctrl={ctrl} />
      <FilePaneModals ctrl={ctrl} />
    </div>
  );
}
