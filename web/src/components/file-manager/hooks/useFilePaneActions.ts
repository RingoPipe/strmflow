import React, { useCallback } from 'react';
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

  const handleMkdir = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !listing || !mkdirName.trim()) return;
    setMkdirError?.('');
    setMkdirBusy(true);
    try {
      await fileManagerApi.fmMkdir({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        parent_path: listing.current_path,
        parent_id: listing.current_id,
        name: mkdirName.trim(),
      });
      notify('success', `已新建文件夹「${mkdirName.trim()}」`);
      setMkdirName('');
      setMkdirError?.('');
      setShowMkdir(false);
      onAnyPaneShouldReload();
    } catch (err: unknown) {
      const msg = getErrorMessage(err, '新建文件夹失败');
      setMkdirError?.(msg);
      notify('error', msg);
    } finally {
      setMkdirBusy(false);
    }
  };

  const handleSingleRename = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !renameTarget || !renameDraft.trim()) return;
    setRenameError?.('');
    setRenameBusy(true);
    try {
      await fileManagerApi.fmRename({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        item_id: renameTarget.id,
        new_name: renameDraft.trim(),
      });
      notify('success', `已重命名为「${renameDraft.trim()}」`);
      setRenameError?.('');
      setRenameTarget(null);
      onAnyPaneShouldReload();
    } catch (err: unknown) {
      const msg = getErrorMessage(err, '重命名失败');
      setRenameError?.(msg);
      notify('error', msg);
    } finally {
      setRenameBusy(false);
    }
  };

  const handleDelete = useCallback(
    async (itemsToDelete: FmEntry[]) => {
      if (!activeMedium || itemsToDelete.length === 0) return;
      const gd = activeMedium.medium === 'gdrive';
      if (!(await confirmDialog(buildDeleteConfirmOptions(activeMedium, itemsToDelete)))) {
        return;
      }

      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmDelete({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: itemsToDelete.map((i) => i.id),
        });
        const feedback = formatBatchOpFeedback('删除', gd ? '移入回收站' : '删除', res);
        notify(feedback.type, feedback.text);
        onAnyPaneShouldReload();
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, '删除失败'));
      } finally {
        setBusyAction(false);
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
