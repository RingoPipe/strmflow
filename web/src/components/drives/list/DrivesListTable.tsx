import type { AccountPool, ActiveJob, DriveRecord, GoogleAccount } from '../../../types';
import { Panel, stickyActionThCls, tableThCls } from '../../UiPrimitives';
import { DriveListRow } from './DriveListRow';
import { buildDriveRowViewModel } from './driveListHelpers';
import type { DriveRowActionHandlers, PendingDriveJob } from './driveListTypes';

export function DrivesListTable({
  drives,
  accounts,
  pools,
  driveJobById,
  pendingJobs,
  jobsFetchedAt,
  actions,
}: {
  drives: DriveRecord[];
  accounts: GoogleAccount[];
  pools: AccountPool[];
  driveJobById: Map<string, ActiveJob>;
  pendingJobs: Record<string, PendingDriveJob>;
  jobsFetchedAt: number;
  actions: DriveRowActionHandlers;
}) {
  return (
    <Panel noPad>
      <div className="overflow-x-auto">
        <table className="w-full border-collapse">
          <thead>
            <tr>
              <th className={tableThCls}>网盘名称 / Drive ID</th>
              <th className={tableThCls}>所属账号</th>
              <th className={tableThCls}>索引节点数 / 同步进度</th>
              <th className={tableThCls}>游标 / Push 状态</th>
              <th className={tableThCls}>备注</th>
              <th className={stickyActionThCls}>操作</th>
            </tr>
          </thead>
          <tbody>
            {drives.length === 0 ? (
              <tr>
                <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
                  暂未添加网盘
                </td>
              </tr>
            ) : (
              drives.map((drive) => {
                const row = buildDriveRowViewModel(
                  drive,
                  accounts,
                  pools,
                  driveJobById,
                  pendingJobs
                );
                return (
                  <DriveListRow
                    key={drive.drive_id}
                    row={row}
                    jobsFetchedAt={jobsFetchedAt}
                    actions={actions}
                  />
                );
              })
            )}
          </tbody>
        </table>
      </div>
    </Panel>
  );
}
