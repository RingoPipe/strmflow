import { useMemo, useState } from 'react';
import type { DriveRecord } from '../../../types/drives';
import { drivesApi } from '../../../api/drives';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { Modal } from '../../ui/Modal';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { btnPrimaryCls, btnSecondaryCls, tableTdCls, tableThCls } from '../../ui/styles';
import { useConfirm } from '../../ui/confirmContext';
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
}: {
  open?: boolean;
  discovered: DiscoveredDrivesData;
  drives: DriveRecord[];
  onClose: () => void;
}) {
  const confirmDialog = useConfirm();
  const [addingAll, setAddingAll] = useState(false);
  const [addingDriveIds, setAddingDriveIds] = useState<Set<string>>(() => new Set());
  const existingDriveIds = useMemo(() => new Set(drives.map((d) => d.drive_id)), [drives]);
  const pendingDrives = useMemo(
    () => discovered.shared_drives.filter((sd) => !existingDriveIds.has(sd.id)),
    [discovered.shared_drives, existingDriveIds]
  );

  const handleAddAll = async () => {
    if (addingAll || addingDriveIds.size > 0) {
      return;
    }
    setAddingAll(true);
    let added = 0;
    let failed = 0;
    let lastError = '';
    try {
      for (const sd of pendingDrives) {
        try {
          await drivesApi.saveDrive({
            drive_id: sd.id,
            account_id: discovered.accountId,
            drive_name: sd.name,
            is_team_drive: true,
          });
          added++;
        } catch (e: unknown) {
          failed++;
          lastError = getErrorMessage(e);
        }
      }
      if (failed === 0) {
        notify('success', `已批量添加 ${added} 个共享盘`);
      } else if (added > 0) {
        notify('error', `批量添加完成：成功 ${added} 个，失败 ${failed} 个（${lastError}）`);
      } else {
        notify('error', `批量添加失败（${failed} 个）：${lastError}`);
      }
      try {
        await refreshAccountsDomain();
      } catch (e: unknown) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      setAddingAll(false);
    }
  };

  const handleAddSingle = async (sd: { id: string; name: string }) => {
    if (addingAll || addingDriveIds.has(sd.id)) {
      return;
    }
    setAddingDriveIds((prev) => {
      const next = new Set(prev);
      next.add(sd.id);
      return next;
    });
    try {
      await drivesApi.saveDrive({
        drive_id: sd.id,
        account_id: discovered.accountId,
        drive_name: sd.name,
        is_team_drive: true,
      });
      await refreshAccountsDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setAddingDriveIds((prev) => {
        const next = new Set(prev);
        next.delete(sd.id);
        return next;
      });
    }
  };

  return (
    <Modal
      open={open}
      title={`可访问共享盘 - ${discovered.email} (${discovered.shared_drives.length})`}
      widthCls="max-w-2xl"
      onClose={onClose}
      footer={
        <button
          type="button"
          disabled={addingAll || addingDriveIds.size > 0 || pendingDrives.length === 0}
          onClick={() => void handleAddAll()}
          className={btnPrimaryCls}
        >
          {addingAll ? '添加中...' : '一键添加全部'}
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
        <tbody className="sf-tbody">
          {discovered.shared_drives.map((sd) => {
            const exists = existingDriveIds.has(sd.id);
            const isAdding = addingDriveIds.has(sd.id);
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
                            await refreshAccountsDomain();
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
                      disabled={addingAll || isAdding}
                      onClick={() => void handleAddSingle(sd)}
                      className={btnSecondaryCls}
                    >
                      {isAdding ? '添加中...' : '添加'}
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
