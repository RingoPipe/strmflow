import { useState } from 'react';
import type { CloudNode, DriveRecord } from '../../../types/drives';
import type { TaskFolderMapping } from '../../../types/tasks';
import { notify } from '../../../stores/toastStore';
import { useCloudTreeBrowser } from '../../shared/useCloudTreeBrowser';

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

  const browseDrive = async (drive: DriveRecord, folderId = '', folderLabel = '') => {
    onSwitchToTreeTab();
    await browseCloudTree(drive.drive_id, drive.drive_name, folderId, folderLabel);
  };

  const toggleSelectFolder = (item: CloudNode) => {
    const fullPath = currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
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
  };

  const selectedList = Object.values(selectedMap);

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
