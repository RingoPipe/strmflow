import {
  ChevronRight,
  File,
  Folder,
  FolderPlus,
  RefreshCw,
} from 'lucide-react';
import {
  Panel,
  Toolbar,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import { formatBytes } from './driveHelpers';
import type { DriveTreeController } from './useDriveTree';

export function DirectoryTreeBrowser({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    drives,
    onCreateTaskFromFolders,
    browserDriveId,
    currentPath,
    breadcrumbs,
    treeItems,
    loadingTree,
    selectedMap,
    setSelectedMap,
    browseDrive,
    toggleSelectFolder,
    selectedList,
  } = ctrl;

  return (
        <div className="space-y-3">
          <Toolbar
            left={
              <div className="flex flex-wrap items-center gap-2">
                <select
                  value={browserDriveId}
                  onChange={(e) => {
                    const drv = drives.find((x) => x.drive_id === e.target.value);
                    setSelectedMap({});
                    if (drv) browseDrive(drv);
                  }}
                  className={`${selectInlineCls} w-52`}
                >
                  {drives.map((d) => (
                    <option key={d.drive_id} value={d.drive_id}>
                      {d.drive_name} ({d.total_nodes.toLocaleString()})
                    </option>
                  ))}
                </select>

                <div className="flex flex-wrap items-center gap-1 text-xs bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 rounded-md px-3 h-8">
                  {breadcrumbs.map((b, idx) => {
                    const drv = drives.find((d) => d.drive_id === browserDriveId);
                    return (
                      <span key={b.id} className="inline-flex items-center gap-1">
                        {idx > 0 && <ChevronRight className="h-3.5 w-3.5 text-slate-400" />}
                        <button
                          type="button"
                          onClick={() => drv && browseDrive(drv, b.id, b.name)}
                          className="text-blue-600 dark:text-blue-400 hover:underline font-medium"
                        >
                          {b.name}
                        </button>
                      </span>
                    );
                  })}
                </div>
              </div>
            }
            right={
              <button
                type="button"
                disabled={selectedList.length === 0}
                onClick={() => onCreateTaskFromFolders(browserDriveId, selectedList)}
                className={btnPrimaryCls}
              >
                <FolderPlus className="h-3.5 w-3.5" />
                以勾选的 {selectedList.length} 个文件夹新建任务
              </button>
            }
          />

          <Panel noPad>
            <div className="h-[calc(100vh-210px)] min-h-[420px] overflow-y-auto">
              <table className="w-full border-collapse">
                <thead>
                  <tr>
                    <th className={`${tableThCls} w-12`}>选择</th>
                    <th className={tableThCls}>名称</th>
                    <th className={`${tableThCls} w-32`}>大小</th>
                    <th className={`${tableThCls} w-64`}>Node ID</th>
                    <th className={stickyActionThCls}>操作</th>
                  </tr>
                </thead>
                <tbody>
                  {loadingTree ? (
                    <tr>
                      <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                        加载中...
                      </td>
                    </tr>
                  ) : treeItems.length === 0 ? (
                    <tr>
                      <td colSpan={5} className="py-12 text-center text-xs text-slate-400">
                        空目录
                      </td>
                    </tr>
                  ) : (
                    treeItems.map((item) => {
                      const drv = drives.find((d) => d.drive_id === browserDriveId);
                      const checked = Boolean(selectedMap[item.id]);
                      const fullPath =
                        currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
                      return (
                        <tr
                          key={item.id}
                          className="group/row hover:bg-slate-50 dark:hover:bg-zinc-800/60"
                        >
                          <td className={tableTdCls}>
                            {item.is_dir && (
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleSelectFolder(item)}
                                className="h-3.5 w-3.5 rounded border-slate-300 text-blue-600 cursor-pointer"
                              />
                            )}
                          </td>
                          <td className={tableTdCls}>
                            <div
                              onClick={() =>
                                item.is_dir && drv && browseDrive(drv, item.id, item.name)
                              }
                              className={`inline-flex items-center gap-2 ${
                                item.is_dir ? 'cursor-pointer hover:text-blue-600 font-medium' : ''
                              }`}
                            >
                              {item.is_dir ? (
                                <Folder className="h-4 w-4 text-amber-500 shrink-0" />
                              ) : (
                                <File className="h-4 w-4 text-slate-400 shrink-0" />
                              )}
                              <span>{item.name}</span>
                            </div>
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs text-slate-500`}>
                            {item.is_dir ? '-' : formatBytes(item.size)}
                          </td>
                          <td className={`${tableTdCls} font-mono text-xs text-slate-400`}>
                            {item.id}
                          </td>
                          <td className={stickyActionTdCls}>
                            {item.is_dir && (
                              <button
                                type="button"
                                onClick={() =>
                                  onCreateTaskFromFolders(browserDriveId, [
                                    {
                                      cloud_path: fullPath,
                                      cloud_folder_id: item.id,
                                      strm_sub_dir: item.name,
                                      local_mount_path: '',
                                    },
                                  ])
                                }
                                className={btnGhostCls}
                              >
                                创建任务
                              </button>
                            )}
                          </td>
                        </tr>
                      );
                    })
                  )}
                </tbody>
              </table>
            </div>
          </Panel>
        </div>
  );
}
