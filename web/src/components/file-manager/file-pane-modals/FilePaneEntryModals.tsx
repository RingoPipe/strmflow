import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { MkdirModal } from '../modals/MkdirModal';
import { SingleRenameModal } from '../modals/SingleRenameModal';
import { useFilePaneModalsContext } from '../context/filePaneContext';

export function FilePaneEntryModals() {
  const {
    showMkdir,
    setShowMkdir,
    mkdirName,
    setMkdirName,
    mkdirBusy,
    mkdirError,
    setMkdirError,
    renameTarget,
    setRenameTarget,
    renameDraft,
    setRenameDraft,
    renameBusy,
    renameError,
    setRenameError,
    handleMkdir,
    handleSingleRename,
  } = useFilePaneModalsContext();

  return (
    <>
      <LazyModalPresence open={showMkdir}>
        {(open) => (
          <MkdirModal
            open={open}
            name={mkdirName}
            busy={mkdirBusy}
            error={mkdirError || undefined}
            onNameChange={(val) => {
              setMkdirName(val);
              if (mkdirError) setMkdirError('');
            }}
            onSubmit={handleMkdir}
            onClose={() => {
              setShowMkdir(false);
              setMkdirError('');
            }}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={renameTarget}>
        {(target, open) => (
          <SingleRenameModal
            open={open}
            originalName={target.name}
            draft={renameDraft}
            busy={renameBusy}
            error={renameError || undefined}
            onDraftChange={(val) => {
              setRenameDraft(val);
              if (renameError) setRenameError('');
            }}
            onSubmit={handleSingleRename}
            onClose={() => {
              setRenameTarget(null);
              setRenameError('');
            }}
          />
        )}
      </LazyModalPresence>
    </>
  );
}
