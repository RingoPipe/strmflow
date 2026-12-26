import { File, Folder, FolderPlus } from 'lucide-react';
import { Checkbox } from '../ui/FormControls';
import { Panel, Toolbar } from '../ui/Layout';
import {
  btnGhostCls,
  btnPrimaryCls,
  selectInlineCls,
  stickyActionScrollCls,
  stickyActionTdCls,
  stickyActionThCls,
  tableTdCls,
  tableThCls,
} from '../ui/styles';
import { CloudDirTree, CloudTreeBreadcrumbs } from '../shared/CloudDirTree';
import { buildChildCloudPath, formatBytes, toSafeNonNegativeInt } from './driveHelpers';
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
          <div className="flex flex-wrap items-center gap-2 w-full sm:w-auto">
            <select
              aria-label="选择浏览网盘"
              value={currentDrive ? browserDriveId : ''}
              disabled={drives.length === 0}
              onChange={(e) => {
                const drv = drives.find((x) => x.drive_id === e.target.value);
                setSelectedMap({});
                if (drv) void browseDrive(drv);
              }}
              className={`${selectInlineCls} w-full sm:w-52`}
            >
              {drives.length === 0 && <option value="">暂无可用网盘</option>}
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name} ({toSafeNonNegativeInt(d.total_nodes).toLocaleString()})
                </option>
              ))}
            </select>

            <CloudTreeBreadcrumbs
              breadcrumbs={breadcrumbs}
              onNavigate={(b) => currentDrive && browseDrive(currentDrive, b.id, b.name)}
              className="flex flex-wrap items-center gap-1 text-xs bg-surface-card border border-border-default rounded-md px-3 py-1.5 min-h-[36px] max-w-full"
            />
          </div>
        }
        right={
          <button
            type="button"
            disabled={selectedList.length === 0 || !browserDriveId}
            onClick={() => browserDriveId && onCreateTaskFromFolders(browserDriveId, selectedList)}
            className={btnPrimaryCls}
          >
            <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
            以勾选的 {selectedList.length} 个文件夹新建任务
          </button>
        }
      />

      <Panel noPad title="网盘目录树" count={treeItems.length}>
        <CloudDirTree
          variant="table"
          hideBreadcrumbs
          scrollContainerClassName={`sf-drive-tree-h min-h-[360px] overflow-y-auto ${stickyActionScrollCls}`}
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
              <th scope="col" className={`${tableThCls} hidden md:table-cell w-64`}>
                Node ID
              </th>
              <th scope="col" className={stickyActionThCls}>
                操作
              </th>
            </tr>
          }
          renderRow={(item) => {
            const checked = Boolean(selectedMap[item.id]);
            const fullPath = buildChildCloudPath(currentPath, item.name);
            return (
              <tr key={item.id} className="group/row hover:bg-surface-subtle/60">
                <td className={`${tableTdCls} !px-1 lg:!px-4 !py-0 lg:!py-3`}>
                  {item.is_dir && (
                    <Checkbox
                      aria-label={`选择文件夹 ${item.name}`}
                      checked={checked}
                      onChange={() => toggleSelectFolder(item)}
                    />
                  )}
                </td>
                <td className={tableTdCls}>
                  {item.is_dir ? (
                    <button
                      type="button"
                      disabled={!currentDrive}
                      title={`打开文件夹 ${item.name}`}
                      onClick={() => currentDrive && browseDrive(currentDrive, item.id, item.name)}
                      className="inline-flex items-center gap-2 text-left cursor-pointer hover:text-ink-success font-medium rounded transition-colors disabled:opacity-50 disabled:cursor-not-allowed"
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
                <td
                  className={`${tableTdCls} hidden md:table-cell font-mono text-xs text-ink-muted`}
                >
                  {item.id}
                </td>
                <td className={stickyActionTdCls}>
                  {item.is_dir && (
                    <button
                      type="button"
                      disabled={!browserDriveId}
                      title={`为文件夹 ${item.name} 创建任务`}
                      onClick={() =>
                        browserDriveId &&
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
