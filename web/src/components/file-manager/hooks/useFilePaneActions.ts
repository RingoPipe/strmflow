import React, { useCallback, useEffect, useRef } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { useConfirm } from '../../ui/confirmContext';
import { getErrorMessage } from '../../../utils/error';
import { buildDeleteConfirmOptions, formatBatchOpFeedback } from './filePaneActionHelpers';
import { useFilePaneDownloads } from './useFilePaneDownloads';
import { useFilePaneTransfers } from './useFilePaneTransfers';

export function useFilePaneActions({
  activeMedium,
  listing,
  selectedItems,
  mkdirName,
  setMkdirName,
  setMkdirBusy,
  setMkdirError,
  setShowMkdir,
  renameTarget,
  renameDraft,
  setRenameTarget,
  setRenameBusy,
  setRenameError,
  setBusyAction,
  onAnyPaneShouldReload,
  onMediaChanged,
}: {
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  selectedItems: FmEntry[];
  mkdirName: string;
  setMkdirName: React.Dispatch<React.SetStateAction<string>>;
  setMkdirBusy: React.Dispatch<React.SetStateAction<boolean>>;
  setMkdirError?: React.Dispatch<React.SetStateAction<string>>;
  setShowMkdir: React.Dispatch<React.SetStateAction<boolean>>;
  renameTarget: FmEntry | null;
  renameDraft: string;
  setRenameTarget: React.Dispatch<React.SetStateAction<FmEntry | null>>;
  setRenameBusy: React.Dispatch<React.SetStateAction<boolean>>;
  setRenameError?: React.Dispatch<React.SetStateAction<string>>;
  setBusyAction: React.Dispatch<React.SetStateAction<boolean>>;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
}) {
  const confirmDialog = useConfirm();
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const { handleDownloadArchive, handleDownloadDirect } = useFilePaneDownloads({
    activeMedium,
    setBusyAction,
  });

  const {
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  } = useFilePaneTransfers({
    activeMedium,
    listing,
    selectedItems,
    setBusyAction,
    onAnyPaneShouldReload,
    onMediaChanged,
  });

  const handleMkdir = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      const trimmed = mkdirName.trim();
      if (!activeMedium || !listing || !trimmed) return;
      setMkdirError?.('');
      setMkdirBusy(true);
      try {
        await fileManagerApi.fmMkdir({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          parent_path: listing.current_path,
          parent_id: listing.current_id,
          name: trimmed,
        });
        notify('success', `已新建文件夹「${trimmed}」`);
        if (mountedRef.current) {
          setMkdirName('');
          setMkdirError?.('');
          setShowMkdir(false);
          onAnyPaneShouldReload();
        }
      } catch (err: unknown) {
        const msg = getErrorMessage(err, '新建文件夹失败');
        if (mountedRef.current) {
          setMkdirError?.(msg);
        }
        notify('error', msg);
      } finally {
        if (mountedRef.current) {
          setMkdirBusy(false);
        }
      }
    },
    [
      activeMedium,
      listing,
      mkdirName,
      onAnyPaneShouldReload,
      setMkdirBusy,
      setMkdirError,
      setMkdirName,
      setShowMkdir,
    ]
  );

  const handleSingleRename = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      const trimmed = renameDraft.trim();
      if (!activeMedium || !renameTarget || !trimmed) return;
      setRenameError?.('');
      setRenameBusy(true);
      try {
        await fileManagerApi.fmRename({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: renameTarget.id,
          new_name: trimmed,
        });
        notify('success', `已重命名为「${trimmed}」`);
        if (mountedRef.current) {
          setRenameError?.('');
          setRenameTarget(null);
          onAnyPaneShouldReload();
        }
      } catch (err: unknown) {
        const msg = getErrorMessage(err, '重命名失败');
        if (mountedRef.current) {
          setRenameError?.(msg);
        }
        notify('error', msg);
      } finally {
        if (mountedRef.current) {
          setRenameBusy(false);
        }
      }
    },
    [
      activeMedium,
      onAnyPaneShouldReload,
      renameDraft,
      renameTarget,
      setRenameBusy,
      setRenameError,
      setRenameTarget,
    ]
  );

  const handleDelete = useCallback(
    async (itemsToDelete: FmEntry[]) => {
      if (!activeMedium || itemsToDelete.length === 0) return;
      const gd = activeMedium.medium === 'gdrive';
      if (!(await confirmDialog(buildDeleteConfirmOptions(activeMedium, itemsToDelete)))) {
        return;
      }
      if (!mountedRef.current) return;

      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmDelete({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: itemsToDelete.map((i) => i.id),
        });
        const feedback = formatBatchOpFeedback('删除', gd ? '移入回收站' : '删除', res);
        notify(feedback.type, feedback.text);
        if (mountedRef.current) {
          onAnyPaneShouldReload();
        }
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, '删除失败'));
      } finally {
        if (mountedRef.current) {
          setBusyAction(false);
        }
      }
    },
    [activeMedium, confirmDialog, onAnyPaneShouldReload, setBusyAction]
  );

  return {
    handleMkdir,
    handleSingleRename,
    handleDelete,
    handleDownloadDirect,
    handleDownloadArchive,
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  };
}
