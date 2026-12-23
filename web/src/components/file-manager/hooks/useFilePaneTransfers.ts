import type React from 'react';
import { useCallback } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { useConfirm } from '../../ui/confirmContext';
import { getErrorMessage } from '../../../utils/error';
import { copyToClipboard } from '../../../utils/clipboard';
import {
  formatBatchOpFeedback,
  resolveRefreshPaths,
  type TransferAction,
  type TransferSource,
  type TransferTarget,
} from './filePaneActionHelpers';

export function useFilePaneTransfers({
  activeMedium,
  listing,
  selectedItems,
  setBusyAction,
  onAnyPaneShouldReload,
  onMediaChanged,
}: {
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  selectedItems: FmEntry[];
  setBusyAction: React.Dispatch<React.SetStateAction<boolean>>;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
}) {
  const confirmDialog = useConfirm();

  const executeTransfer = useCallback(
    async (action: TransferAction, src: TransferSource, target: TransferTarget) => {
      if (src.item_ids.length === 0) return;
      const actionLabel = action === 'move' ? '移动' : '复制';
      setBusyAction(true);
      try {
        const payload = {
          src_medium: src.medium,
          src_drive_id: src.drive_id,
          item_ids: src.item_ids,
          dst_medium: target.medium,
          dst_drive_id: target.drive_id,
          dst_path: target.path,
          dst_folder_id: target.folder_id,
          ...(action === 'move' && target.migration ? { migration: target.migration } : {}),
        };
        const res =
          action === 'move'
            ? await fileManagerApi.fmMove(payload)
            : await fileManagerApi.fmCopy(payload);
        const feedback = formatBatchOpFeedback(actionLabel, actionLabel, res);
        notify(feedback.type, feedback.text);
        onAnyPaneShouldReload();
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, `${actionLabel}失败`));
      } finally {
        setBusyAction(false);
      }
    },
    [onAnyPaneShouldReload, setBusyAction]
  );

  const handleTransferSelectedTo = async (action: TransferAction, target: TransferTarget) => {
    if (!activeMedium || selectedItems.length === 0) return;
    await executeTransfer(
      action,
      {
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        item_ids: selectedItems.map((i) => i.id),
      },
      target
    );
  };

  const handleNotifyRefresh = async (
    refreshRclone: boolean,
    refreshEmby: boolean,
    overridePaths?: string[]
  ) => {
    if (!activeMedium || !listing) return;
    const paths = resolveRefreshPaths(overridePaths, selectedItems, listing.current_path);
    setBusyAction(true);
    try {
      const res = await fileManagerApi.fmNotifyRefresh({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        paths,
        refresh_rclone: refreshRclone,
        refresh_emby: refreshEmby,
      });
      notify('success', res.messages[0] || '刷新通知已发送');
    } catch (err: unknown) {
      notify('error', getErrorMessage(err, '触发刷新失败'));
    } finally {
      setBusyAction(false);
    }
  };

  const handleRemoveCustomRoot = async () => {
    if (!activeMedium || !activeMedium.removable) return;
    if (
      !(await confirmDialog({
        title: '移除快捷目录',
        message: `确定从快捷目录移除「${activeMedium.label}」吗？（不会删除磁盘文件）`,
        confirmLabel: '确认移除',
      }))
    ) {
      return;
    }
    try {
      await fileManagerApi.fmDeleteRoot(activeMedium.id);
      notify('info', `已移除快捷目录「${activeMedium.label}」`);
      await onMediaChanged();
    } catch (err: unknown) {
      notify('error', getErrorMessage(err, '移除失败'));
    }
  };

  const handleCopyPath = async (text: string) => {
    const ok = await copyToClipboard(text);
    if (ok) {
      notify('info', `已复制路径：${text}`);
    } else {
      notify('error', `复制路径失败：${text}`);
    }
  };

  return {
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  };
}
