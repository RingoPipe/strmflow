import { memo } from 'react';
import { FilePaneProvider } from './context/FilePaneProvider';
import { FilePaneContextMenu } from './FilePaneContextMenu';
import { FilePaneModals } from './FilePaneModals';
import { FilePaneTable } from './FilePaneTable';
import { FilePaneToolbar } from './FilePaneToolbar';
import type { FilePaneProps } from './fileManagerTypes';
import { useFilePaneState } from './hooks/useFilePaneState';

export const FilePaneView = memo(function FilePaneView(props: FilePaneProps) {
  const ctrl = useFilePaneState(props);

  return (
    <FilePaneProvider ctrl={ctrl}>
      <div
        onMouseDown={ctrl.onActivatePane}
        onFocus={ctrl.onActivatePane}
        className={`relative flex flex-col rounded-[14px] border surface-card overflow-hidden min-w-0 transition-[border-color,box-shadow] duration-200 ${
          ctrl.dropHighlight?.targetKey === '__pane__'
            ? ctrl.dropHighlight.forbidden
              ? 'border-border-warning ring-2 ring-amber-400/35'
              : 'border-ink-success ring-2 ring-emerald-500/20'
            : ctrl.isActivePane && ctrl.paneLabel
              ? 'border-border-strong shadow-card-hover'
              : 'border-border-default'
        }`}
      >
        <FilePaneToolbar />
        <FilePaneTable />
        <FilePaneContextMenu />
        <FilePaneModals />
      </div>
    </FilePaneProvider>
  );
});
