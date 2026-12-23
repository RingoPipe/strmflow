import { FilePaneEntryModals } from './file-pane-modals/FilePaneEntryModals';
import { FilePaneItemActionModals } from './file-pane-modals/FilePaneItemActionModals';
import { FilePaneWorkflowModals } from './file-pane-modals/FilePaneWorkflowModals';

export function FilePaneModals() {
  return (
    <>
      <FilePaneEntryModals />
      <FilePaneItemActionModals />
      <FilePaneWorkflowModals />
    </>
  );
}
