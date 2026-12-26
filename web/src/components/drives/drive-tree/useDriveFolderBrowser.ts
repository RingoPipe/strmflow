import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { CloudNode, DriveRecord } from '../../../types/drives';
import type { TaskFolderMapping } from '../../../types/tasks';
import { notify } from '../../../stores/toastStore';
import { useCloudTreeBrowser } from '../../shared/useCloudTreeBrowser';
import { buildChildCloudPath } from '../driveHelpers';

export function useDriveFolderBrowser({
  initialDriveId,
  onSwitchToTreeTab,
}: {
  initialDriveId: string;
  onSwitchToTreeTab: () => void;
}) {
  const {
    rootId: browserDriveId,
    setRootId: setBrowserDriveId,
    currentPath,
    breadcrumbs,
    items: treeItems,
    loading: loadingTree,
    browse: browseCloudTree,
  } = useCloudTreeBrowser<CloudNode>({
    initialRootId: initialDriveId,
    onError: (err) => notify('error', err.message),
  });
  const [selectedMap, setSelectedMap] = useState<Record<string, TaskFolderMapping>>({});
  const onSwitchToTreeTabRef = useRef(onSwitchToTreeTab);
  useEffect(() => {
    onSwitchToTreeTabRef.current = onSwitchToTreeTab;
  }, [onSwitchToTreeTab]);

  const browseDrive = useCallback(
    async (drive: DriveRecord, folderId = '', folderLabel = '') => {
      if (!drive?.drive_id) return;
      onSwitchToTreeTabRef.current();
      await browseCloudTree(drive.drive_id, drive.drive_name, folderId, folderLabel);
    },
    [browseCloudTree]
  );

  const toggleSelectFolder = useCallback(
    (item: CloudNode) => {
      if (!item?.id) return;
      const fullPath = buildChildCloudPath(currentPath, item.name);
      setSelectedMap((prev) => {
        const next = { ...prev };
        if (next[item.id]) {
          delete next[item.id];
        } else {
          next[item.id] = {
            cloud_path: fullPath,
            cloud_folder_id: item.id,
            strm_sub_dir: item.name,
            local_mount_path: '',
          };
        }
        return next;
      });
    },
    [currentPath]
  );

  const selectedList = useMemo(() => Object.values(selectedMap), [selectedMap]);

  return {
    browserDriveId,
    setBrowserDriveId,
    currentPath,
    breadcrumbs,
    treeItems,
    loadingTree,
    selectedMap,
    setSelectedMap,
    browseDrive,
    toggleSelectFolder,
    selectedList,
  };
}
