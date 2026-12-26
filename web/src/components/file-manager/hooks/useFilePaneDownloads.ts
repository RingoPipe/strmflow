import type React from 'react';
import { useCallback, useEffect, useRef } from 'react';
import type { FmEntry, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi, type FmArchiveFormat } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import { triggerBrowserDownload } from './filePaneActionHelpers';

const DIRECT_DOWNLOAD_MAX_FILES = 5;
const STAGGER_DOWNLOAD_DELAY_MS = 220;

export function useFilePaneDownloads({
  activeMedium,
  setBusyAction,
}: {
  activeMedium: FmStorageMedium | null;
  setBusyAction: React.Dispatch<React.SetStateAction<boolean>>;
}) {
  const downloadTimersRef = useRef<number[]>([]);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      downloadTimersRef.current.forEach((id) => window.clearTimeout(id));
      downloadTimersRef.current = [];
    };
  }, []);

  const handleDownloadArchive = useCallback(
    async (items: FmEntry[], format: FmArchiveFormat = 'zip_store') => {
      if (!activeMedium || items.length === 0) return;
      setBusyAction(true);
      try {
        const res = await fileManagerApi.fmPrepareArchive({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: items.map((i) => i.id),
          format,
        });
        if (!mountedRef.current) return;
        notify('success', `开始打包下载「${res.filename}」（共 ${res.file_count} 个文件）`);
        triggerBrowserDownload(res.download_url, res.filename);
      } catch (err: unknown) {
        if (!mountedRef.current) return;
        notify('error', getErrorMessage(err, '打包下载失败'));
      } finally {
        if (mountedRef.current) {
          setBusyAction(false);
        }
      }
    },
    [activeMedium, setBusyAction]
  );

  const handleDownloadDirect = useCallback(
    async (items: FmEntry[]) => {
      if (!activeMedium || items.length === 0) return;
      const hasDir = items.some((i) => i.is_dir);
      if (hasDir || items.length > DIRECT_DOWNLOAD_MAX_FILES) {
        await handleDownloadArchive(items, 'zip_store');
        return;
      }
      if (items.length === 1) {
        const item = items[0];
        const url = fileManagerApi.fmDownloadUrl({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: item.id,
        });
        triggerBrowserDownload(url, item.name);
        notify('info', `开始下载「${item.name}」`);
        return;
      }
      items.forEach((item, idx) => {
        const url = fileManagerApi.fmDownloadUrl({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_id: item.id,
        });
        const tid = window.setTimeout(() => {
          downloadTimersRef.current = downloadTimersRef.current.filter((x) => x !== tid);
          triggerBrowserDownload(url, item.name);
        }, idx * STAGGER_DOWNLOAD_DELAY_MS);
        downloadTimersRef.current.push(tid);
      });
      notify('info', `已发起 ${items.length} 个文件的直接下载`);
    },
    [activeMedium, handleDownloadArchive]
  );

  return {
    handleDownloadArchive,
    handleDownloadDirect,
  };
}
