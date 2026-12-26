import { useEffect, useMemo, useState } from 'react';
import type { CloudNode } from '../../types/drives';
import type { TaskFolderMapping } from '../../types/tasks';
import { notify } from '../../stores/toastStore';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { CloudDirTree } from '../shared/CloudDirTree';
import { useCloudTreeBrowser } from '../shared/useCloudTreeBrowser';
import { FILE_NAME_COLLATOR } from '../file-manager/hooks/filePaneEntries';

export function TaskDirPickerModal({
  open = true,
  driveId,
  driveName,
  onConfirm,
  onClose,
}: {
  open?: boolean;
  driveId: string;
  driveName: string;
  onConfirm: (picked: TaskFolderMapping[]) => void;
  onClose: () => void;
}) {
  const [checkedDirs, setCheckedDirs] = useState<Record<string, TaskFolderMapping>>({});

  const { currentPath, breadcrumbs, items, loading, browse, reset } =
    useCloudTreeBrowser<CloudNode>({
      initialRootId: driveId,
      onError: (err) => notify('error', err.message),
    });

  useEffect(() => {
    if (!open) {
      reset();
      return;
    }
    setCheckedDirs({});
    void browse(driveId, driveName || driveId);
    return () => {
      reset();
    };
  }, [open, driveId, driveName, browse, reset]);

  const pickerDirs = useMemo(
    () =>
      (Array.isArray(items) ? items : [])
        .filter((i) => i && i.is_dir)
        .sort((a, b) => FILE_NAME_COLLATOR.compare(a.name, b.name)),
    [items]
  );

  const toggleDir = (dir: CloudNode) => {
    const normalizedBase = (currentPath || '/').replace(/\/+$/, '');
    const full = !normalizedBase ? `/${dir.name}` : `${normalizedBase}/${dir.name}`;
    setCheckedDirs((prev) => {
      const next = { ...prev };
      if (next[dir.id]) delete next[dir.id];
      else {
        next[dir.id] = {
          cloud_path: full,
          cloud_folder_id: dir.id,
          strm_sub_dir: dir.name,
          local_mount_path: '',
        };
      }
      return next;
    });
  };

  return (
    <Modal
      open={open}
      title="选择网盘监控文件夹 (支持多选)"
      widthCls="max-w-xl"
      onClose={onClose}
      footer={
        <>
          <span
            role="status"
            aria-live="polite"
            aria-atomic="true"
            className="text-xs text-ink-muted mr-auto tabular-nums"
          >
            已勾选 {Object.keys(checkedDirs).length} 个文件夹
          </span>
          <button type="button" onClick={onClose} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={Object.keys(checkedDirs).length === 0}
            onClick={() => {
              onConfirm(Object.values(checkedDirs));
              onClose();
            }}
            className={btnPrimaryCls}
          >
            添加所选目录
          </button>
        </>
      }
    >
      <CloudDirTree
        breadcrumbs={breadcrumbs}
        onNavigateBreadcrumb={(b) => void browse(driveId, driveName || driveId, b.id, b.name)}
        items={pickerDirs}
        loading={loading}
        emptyText="当前目录无子文件夹"
        isItemSelected={(dir) => Boolean(checkedDirs[dir.id])}
        onToggleSelect={toggleDir}
        onEnterDir={(dir) => void browse(driveId, driveName || driveId, dir.id, dir.name)}
      />
    </Modal>
  );
}
