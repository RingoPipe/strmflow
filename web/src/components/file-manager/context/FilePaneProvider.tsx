import type { ReactNode } from 'react';
import type { FilePaneController } from '../hooks/useFilePaneState';
import {
  FilePaneDndContext,
  FilePaneMetaContext,
  FilePaneModalsContext,
  FilePaneNavigationContext,
  FilePaneSearchContext,
  FilePaneSelectionContext,
} from './filePaneContext';
import {
  useFilePaneMetaSlice,
  useFilePaneNavigationSlice,
  useFilePaneSearchSlice,
} from './useFilePaneCoreSlices';
import {
  useFilePaneDndSlice,
  useFilePaneModalsSlice,
  useFilePaneSelectionSlice,
} from './useFilePaneInteractionSlices';

export function FilePaneProvider({
  ctrl,
  children,
}: {
  ctrl: FilePaneController;
  children: ReactNode;
}) {
  const pane = useFilePaneMetaSlice(ctrl);
  const navigation = useFilePaneNavigationSlice(ctrl);
  const search = useFilePaneSearchSlice(ctrl);
  const selection = useFilePaneSelectionSlice(ctrl);
  const modals = useFilePaneModalsSlice(ctrl);
  const dnd = useFilePaneDndSlice(ctrl);

  return (
    <FilePaneMetaContext.Provider value={pane}>
      <FilePaneNavigationContext.Provider value={navigation}>
        <FilePaneSearchContext.Provider value={search}>
          <FilePaneSelectionContext.Provider value={selection}>
            <FilePaneModalsContext.Provider value={modals}>
              <FilePaneDndContext.Provider value={dnd}>{children}</FilePaneDndContext.Provider>
            </FilePaneModalsContext.Provider>
          </FilePaneSelectionContext.Provider>
        </FilePaneSearchContext.Provider>
      </FilePaneNavigationContext.Provider>
    </FilePaneMetaContext.Provider>
  );
}
