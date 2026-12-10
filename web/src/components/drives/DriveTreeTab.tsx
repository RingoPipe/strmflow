import { File, Folder, FolderPlus } from 'lucide-react';
import {
  Panel,
  Toolbar,
  btnGhostCls,
  btnPrimaryCls,
  selectInlineCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import { stickyActionScrollCls } from '../ui/styles';
import { CloudDirTree, CloudTreeBreadcrumbs } from '../shared/CloudDirTree';
import { formatBytes } from './driveHelpers';
import type { DriveTreeController } from './useDriveTree';

export function DriveTreeTab({ ctrl }: { ctrl: DriveTreeController }) {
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

  const currentDrive = drives.find((d) => d.drive_id === browserDriveId);

  return (
    <div className="space-y-3">
      <Toolbar
        left={
          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label="选择浏览网盘"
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

            <CloudTreeBreadcrumbs
              breadcrumbs={breadcrumbs}
              onNavigate={(b) => currentDrive && browseDrive(currentDrive, b.id, b.name)}
              className="flex flex-wrap items-center gap-1 text-xs bg-white dark:bg-zinc-900 border border-slate-200 dark:border-zinc-800 rounded-md px-3 h-8"
            />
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
        <CloudDirTree
          variant="table"
          hideBreadcrumbs
          scrollContainerClassName={`h-[calc(100vh-210px)] min-h-[420px] overflow-y-auto ${stickyActionScrollCls}`}
          breadcrumbs={breadcrumbs}
          onNavigateBreadcrumb={(b) => currentDrive && browseDrive(currentDrive, b.id, b.name)}
          items={treeItems}
          loading={loadingTree}
          emptyText="空目录"
          colSpan={5}
          tableLabel="网盘目录树列表"
          tableHead={
            <tr>
              <th scope="col" className={`${tableThCls} w-12`}>
                选择
              </th>
              <th scope="col" className={tableThCls}>
                名称
              </th>
              <th scope="col" className={`${tableThCls} w-32`}>
                大小
              </th>
              <th scope="col" className={`${tableThCls} w-64`}>
                Node ID
              </th>
              <th scope="col" className={stickyActionThCls}>
                操作
              </th>
            </tr>
          }
          renderRow={(item) => {
            const checked = Boolean(selectedMap[item.id]);
            const fullPath = currentPath === '/' ? `/${item.name}` : `${currentPath}/${item.name}`;
            return (
              <tr key={item.id} className="group/row hover:bg-slate-50 dark:hover:bg-zinc-800/60">
                <td className={tableTdCls}>
                  {item.is_dir && (
                    <input
                      type="checkbox"
                      aria-label={`选择文件夹 ${item.name}`}
                      checked={checked}
                      onChange={() => toggleSelectFolder(item)}
                      className="h-3.5 w-3.5 rounded border-slate-300 text-blue-600 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
                    />
                  )}
                </td>
                <td className={tableTdCls}>
                  {item.is_dir ? (
                    <button
                      type="button"
                      onClick={() => currentDrive && browseDrive(currentDrive, item.id, item.name)}
                      className="inline-flex items-center gap-2 text-left cursor-pointer hover:text-blue-600 dark:hover:text-blue-400 font-medium rounded focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 transition-colors"
                    >
                      <Folder className="h-4 w-4 text-amber-500 shrink-0" aria-hidden="true" />
                      <span>{item.name}</span>
                    </button>
                  ) : (
                    <div className="inline-flex items-center gap-2">
                      <File className="h-4 w-4 text-ink-muted shrink-0" aria-hidden="true" />
                      <span>{item.name}</span>
                    </div>
                  )}
                </td>
                <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>
                  {item.is_dir ? '-' : formatBytes(item.size)}
                </td>
                <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>{item.id}</td>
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
          }}
        />
      </Panel>
    </div>
  );
}
