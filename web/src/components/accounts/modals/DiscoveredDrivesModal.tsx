import { useMemo } from 'react';
import type { DriveRecord } from '../../../types';
import { drivesApi } from '../../../api/drives';
import {
  Modal,
  ScrollableTable,
  btnPrimaryCls,
  btnSecondaryCls,
  tableTdCls,
  tableThCls,
  useConfirm,
} from '../../UiPrimitives';
import { getErrorMessage } from '../../../utils/error';

export interface DiscoveredDrivesData {
  accountId: string;
  email: string;
  shared_drives: { id: string; name: string }[];
}

export function DiscoveredDrivesModal({
  open = true,
  discovered,
  drives,
  onClose,
  onRefreshAll,
  notify,
}: {
  open?: boolean;
  discovered: DiscoveredDrivesData;
  drives: DriveRecord[];
  onClose: () => void;
  onRefreshAll: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const confirmDialog = useConfirm();
  const existingDriveIds = useMemo(() => new Set(drives.map((d) => d.drive_id)), [drives]);

  return (
    <Modal
      open={open}
      title={`可访问共享盘 - ${discovered.email} (${discovered.shared_drives.length})`}
      widthCls="max-w-2xl"
      onClose={onClose}
      footer={
        <button
          type="button"
          onClick={async () => {
            let added = 0;
            for (const sd of discovered.shared_drives) {
              if (!existingDriveIds.has(sd.id)) {
                await drivesApi.saveDrive({
                  drive_id: sd.id,
                  account_id: discovered.accountId,
                  drive_name: sd.name,
                  is_team_drive: true,
                });
                added++;
              }
            }
            notify('success', `已批量添加 ${added} 个共享盘`);
            await onRefreshAll();
          }}
          className={btnPrimaryCls}
        >
          一键添加全部
        </button>
      }
    >
      <ScrollableTable label="可访问共享盘列表">
        <thead>
          <tr>
            <th scope="col" className={tableThCls}>
              共享盘名称
            </th>
            <th scope="col" className={tableThCls}>
              Drive ID
            </th>
            <th scope="col" className={`${tableThCls} text-right`}>
              状态
            </th>
          </tr>
        </thead>
        <tbody>
          {discovered.shared_drives.map((sd) => {
            const exists = existingDriveIds.has(sd.id);
            return (
              <tr key={sd.id}>
                <td className={tableTdCls}>{sd.name}</td>
                <td className={`${tableTdCls} font-mono text-xs text-ink-muted`}>{sd.id}</td>
                <td className={`${tableTdCls} text-right`}>
                  {exists ? (
                    <div className="inline-flex items-center gap-2">
                      <span className="text-xs text-ink-success">已添加</span>
                      <button
                        type="button"
                        onClick={async () => {
                          if (
                            !(await confirmDialog({
                              title: '移除共享盘',
                              message: `确认移除共享盘「${sd.name}」？`,
                              confirmLabel: '确认移除',
                            }))
                          ) {
                            return;
                          }
                          try {
                            await drivesApi.deleteDrive(sd.id);
                            notify('info', `已移除共享盘「${sd.name}」`);
                            await onRefreshAll();
                          } catch (e: unknown) {
                            notify('error', getErrorMessage(e));
                          }
                        }}
                        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 text-xs text-ink-muted hover:text-red-600 dark:hover:text-red-400 transition-colors"
                      >
                        移除
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={async () => {
                        await drivesApi.saveDrive({
                          drive_id: sd.id,
                          account_id: discovered.accountId,
                          drive_name: sd.name,
                          is_team_drive: true,
                        });
                        await onRefreshAll();
                      }}
                      className={btnSecondaryCls}
                    >
                      添加
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </ScrollableTable>
    </Modal>
  );
}
