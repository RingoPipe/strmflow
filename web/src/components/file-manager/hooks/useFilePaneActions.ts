import React, { useCallback } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types';
import { fileManagerApi, type FmArchiveFormat } from '../../../api/filemanager';
import { useConfirm } from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';
import { copyToClipboard } from '../../../utils/clipboard';

export function useFilePaneActions({
  activeMedium,
  listing,
  selectedItems,
  mkdirName,
  setMkdirName,
  setMkdirBusy,
  setShowMkdir,
  renameTarget,
  renameDraft,
  setRenameTarget,
  setRenameBusy,
  setBusyAction,
  onAnyPaneShouldReload,
  onMediaChanged,
  notify,
}: {
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  selectedItems: FmEntry[];
  mkdirName: string;
  setMkdirName: React.Dispatch<React.SetStateAction<string>>;
  setMkdirBusy: React.Dispatch<React.SetStateAction<boolean>>;
  setShowMkdir: React.Dispatch<React.SetStateAction<boolean>>;
  renameTarget: FmEntry | null;
  renameDraft: string;
  setRenameTarget: React.Dispatch<React.SetStateAction<FmEntry | null>>;
  setRenameBusy: React.Dispatch<React.SetStateAction<boolean>>;
  setBusyAction: React.Dispatch<React.SetStateAction<boolean>>;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const confirmDialog = useConfirm();

  const handleMkdir = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !listing || !mkdirName.trim()) return;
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
      setShowMkdir(false);
      onAnyPaneShouldReload();
    } catch (err: unknown) {
      notify('error', getErrorMessage(err, '新建文件夹失败'));
    } finally {
      setMkdirBusy(false);
    }
  };

  const handleSingleRename = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !renameTarget || !renameDraft.trim()) return;
    setRenameBusy(true);
    try {
      await fileManagerApi.fmRename({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        item_id: renameTarget.id,
        new_name: renameDraft.trim(),
      });
      notify('success', `已重命名为「${renameDraft.trim()}」`);
      setRenameTarget(null);
      onAnyPaneShouldReload();
    } catch (err: unknown) {
      notify('error', getErrorMessage(err, '重命名失败'));
    } finally {
      setRenameBusy(false);
    }
  };

  const handleDelete = useCallback(
    async (itemsToDelete: FmEntry[]) => {
      if (!activeMedium || itemsToDelete.length === 0) return;
      const gd = activeMedium.medium === 'gdrive';
      const actionText = gd ? '移入 Google Drive 回收站' : '永久删除';
      const names = itemsToDelete
        .slice(0, 3)
        .map((i) => i.name)
        .join('、');
      const extra = itemsToDelete.length > 3 ? ` 等共 ${itemsToDelete.length} 项` : '';
      if (
        !(await confirmDialog({
          title: gd ? '移入回收站' : '永久删除确认',
          message: `确定要将「${names}${extra}」${actionText}吗？`,
          confirmLabel: gd ? '移入回收站' : '确认删除',
        }))
      ) {
        return;
      }

      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmDelete({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: itemsToDelete.map((i) => i.id),
        });
        if (res.failed > 0) {
          notify(
            'error',
            `删除完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`
          );
        } else {
          notify('success', `已${gd ? '移入回收站' : '删除'} ${res.succeeded} 个项目`);
        }
        onAnyPaneShouldReload();
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, '删除失败'));
      } finally {
        setBusyAction(false);
      }
    },
    [activeMedium, confirmDialog, notify, onAnyPaneShouldReload, setBusyAction]
  );

  const executeTransfer = useCallback(
    async (
      action: 'copy' | 'move',
      src: { medium: string; drive_id: string; item_ids: string[] },
      target: { medium: string; drive_id: string; path: string; folder_id: string }
    ) => {
      if (src.item_ids.length === 0) return;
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
        };
        const res =
          action === 'move'
            ? await fileManagerApi.fmMove(payload)
            : await fileManagerApi.fmCopy(payload);
        if (res.failed > 0) {
          notify(
            'error',
            `${action === 'move' ? '移动' : '复制'}完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`
          );
        } else {
          notify('success', `已${action === 'move' ? '移动' : '复制'} ${res.succeeded} 个项目`);
        }
        onAnyPaneShouldReload();
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, `${action === 'move' ? '移动' : '复制'}失败`));
      } finally {
        setBusyAction(false);
      }
    },
    [notify, onAnyPaneShouldReload, setBusyAction]
  );

  const handleTransferSelectedTo = async (
    action: 'copy' | 'move',
    target: { medium: string; drive_id: string; path: string; folder_id: string }
  ) => {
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
    const paths =
      overridePaths && overridePaths.length > 0
        ? overridePaths
        : selectedItems.length > 0
          ? selectedItems.map((i) => i.path)
          : [listing.current_path];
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

  const triggerBrowserDownload = (url: string, filename?: string) => {
    const a = document.createElement('a');
    a.href = url;
    if (filename) a.download = filename;
    a.rel = 'noopener';
    a.style.display = 'none';
    document.body.appendChild(a);
    a.click();
    window.setTimeout(() => a.remove(), 1000);
  };

  const handleDownloadArchive = useCallback(
    async (items: FmEntry[], format: FmArchiveFormat = 'zip') => {
      if (!activeMedium || items.length === 0) return;
      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmPrepareArchive({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: items.map((i) => i.id),
          format,
        });
        notify('success', `开始打包下载「${res.filename}」（共 ${res.file_count} 个文件）`);
        triggerBrowserDownload(res.download_url, res.filename);
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, '打包下载失败'));
      } finally {
        setBusyAction(false);
      }
    },
    [activeMedium, notify, setBusyAction]
  );

  const handleDownloadDirect = useCallback(
    async (items: FmEntry[], options?: { direct?: boolean }) => {
      if (!activeMedium || items.length === 0) return;
      const hasDir = items.some((i) => i.is_dir);
      if (hasDir || items.length > 5) {
        await handleDownloadArchive(items, 'zip');
        return;
      }
      const useDirect = Boolean(options?.direct && activeMedium.medium !== 'local');
      if (items.length === 1) {
        const item = items[0];
        const url = fileManagerApi.fmDownloadUrl({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: item.id,
          mode: useDirect ? 'direct' : undefined,
        });
        triggerBrowserDownload(url, useDirect ? undefined : item.name);
        notify(
          'info',
          useDirect ? `正在跳转谷歌直链下载「${item.name}」` : `开始下载「${item.name}」`
        );
        return;
      }
      items.forEach((item, idx) => {
        const url = fileManagerApi.fmDownloadUrl({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: item.id,
          mode: useDirect ? 'direct' : undefined,
        });
        window.setTimeout(
          () => triggerBrowserDownload(url, useDirect ? undefined : item.name),
          idx * 220
        );
      });
      notify(
        'info',
        useDirect
          ? `已发起 ${items.length} 个文件的谷歌直链下载`
          : `已发起 ${items.length} 个文件的直接下载`
      );
    },
    [activeMedium, handleDownloadArchive, notify]
  );

  const handleCopyDirectLink = useCallback(
    async (item: FmEntry) => {
      if (!activeMedium || activeMedium.medium === 'local' || item.is_dir) return;
      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmDirectLink({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: item.id,
        });
        const ok = await copyToClipboard(res.url);
        if (ok) {
          notify(
            'success',
            `已复制「${res.filename}」谷歌直链（约 40 分钟有效，请注意勿公开分享）`
          );
        } else {
          notify('error', '复制谷歌直链失败，请检查浏览器剪贴板权限');
        }
      } catch (err: unknown) {
        notify('error', getErrorMessage(err, '获取谷歌直链失败'));
      } finally {
        setBusyAction(false);
      }
    },
    [activeMedium, notify, setBusyAction]
  );

  const handleCopyPath = async (text: string) => {
    const ok = await copyToClipboard(text);
    if (ok) {
      notify('info', `已复制路径：${text}`);
    } else {
      notify('error', `复制路径失败：${text}`);
    }
  };

  return {
    handleMkdir,
    handleSingleRename,
    handleDelete,
    handleDownloadDirect,
    handleCopyDirectLink,
    handleDownloadArchive,
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  };
}
