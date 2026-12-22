import { useCallback, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';

export function useFilePaneModals() {
  const [showMkdir, setShowMkdir] = useState(false);
  const [mkdirName, setMkdirName] = useState('');
  const [mkdirBusy, setMkdirBusy] = useState(false);
  const [mkdirError, setMkdirError] = useState('');

  const [renameTarget, setRenameTarget] = useState<FmEntry | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [renameBusy, setRenameBusy] = useState(false);
  const [renameError, setRenameError] = useState('');

  const [previewTarget, setPreviewTarget] = useState<FmEntry | null>(null);
  const [showBatchRename, setShowBatchRename] = useState(false);
  const [transferAction, setTransferAction] = useState<'copy' | 'move' | null>(null);
  const [showSyncModal, setShowSyncModal] = useState(false);
  const [showCompareStrm, setShowCompareStrm] = useState(false);
  const [showLocalOrganize, setShowLocalOrganize] = useState(false);

  const anyModalOpen = Boolean(
    showMkdir ||
    renameTarget ||
    previewTarget ||
    showBatchRename ||
    transferAction ||
    showSyncModal ||
    showCompareStrm ||
    showLocalOrganize
  );

  const handleStartRename = useCallback((entry: FmEntry) => {
    setRenameTarget(entry);
    setRenameDraft(entry.name);
    setRenameError('');
  }, []);

  return {
    publicState: {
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
      previewTarget,
      setPreviewTarget,
      showBatchRename,
      setShowBatchRename,
      transferAction,
      setTransferAction,
      showSyncModal,
      setShowSyncModal,
      showCompareStrm,
      setShowCompareStrm,
      showLocalOrganize,
      setShowLocalOrganize,
      handleStartRename,
    },
    setMkdirBusy,
    setRenameBusy,
    anyModalOpen,
  };
}
