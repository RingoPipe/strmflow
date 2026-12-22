import { useMemo } from 'react';
import type { AccountPool, GoogleAccount } from '../../../types/accounts';
import type { ActiveJob } from '../../../types/common';
import type { DriveRecord } from '../../../types/drives';
import { useIsMobile } from '../../../hooks/useMediaQuery';
import { buildCarrierLookupIndex } from '../../../utils/streamCalibration';
import { Panel } from '../../ui/Layout';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { stickyActionThCls, tableThCls } from '../../ui/styles';
import { DriveListRow, DriveMobileCard } from './DriveListRow';
import { buildDriveRowViewModel, resolveDriveCarrierMeta } from './driveListHelpers';
import type { DriveCarrierMeta, DriveRowActionHandlers, PendingDriveJob } from './driveListTypes';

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
  const carrierMetaByDriveId = useMemo(() => {
    const carrierIndex = buildCarrierLookupIndex(pools, accounts);
    const map = new Map<string, DriveCarrierMeta>();
    for (const drive of drives) {
      if (!map.has(drive.drive_id)) {
        map.set(drive.drive_id, resolveDriveCarrierMeta(drive, accounts, pools, carrierIndex));
      }
    }
    return map;
  }, [drives, accounts, pools]);

  const isMobile = useIsMobile();

  return (
    <Panel noPad title="已接入网盘" count={drives.length}>
      {isMobile ? (
        drives.length === 0 ? (
          <div className="py-12 text-center text-xs text-ink-muted">暂未添加网盘</div>
        ) : (
          <div className="divide-y divide-border-subtle">
            {drives.map((drive) => {
              const row = buildDriveRowViewModel(
                drive,
                accounts,
                pools,
                driveJobById,
                pendingJobs,
                carrierMetaByDriveId.get(drive.drive_id)
              );
              return (
                <DriveMobileCard
                  key={drive.drive_id}
                  row={row}
                  jobsFetchedAt={jobsFetchedAt}
                  actions={actions}
                />
              );
            })}
          </div>
        )
      ) : (
        <ScrollableTable label="网盘列表" hasStickyActionColumn>
          <thead>
            <tr>
              <th scope="col" className={tableThCls}>
                网盘名称 / Drive ID
              </th>
              <th scope="col" className={tableThCls}>
                所属账号
              </th>
              <th scope="col" className={tableThCls}>
                索引节点数 / 同步进度
              </th>
              <th scope="col" className={tableThCls}>
                游标 / Push 状态
              </th>
              <th scope="col" className={tableThCls}>
                备注
              </th>
              <th scope="col" className={`${stickyActionThCls} w-28`}>
                操作
              </th>
            </tr>
          </thead>
          <tbody className="sf-tbody">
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
                  pendingJobs,
                  carrierMetaByDriveId.get(drive.drive_id)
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
        </ScrollableTable>
      )}
    </Panel>
  );
}
