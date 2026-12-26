import { useEffect, useMemo, useRef, useState } from 'react';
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
  const [removingDriveIds, setRemovingDriveIds] = useState<Set<string>>(() => new Set());
  const mountedRef = useRef(true);
  const addingAllRef = useRef(false);
  const addingDriveIdsRef = useRef<Set<string>>(new Set());
  const removingDriveIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const existingDriveIds = useMemo(() => new Set(drives.map((d) => d.drive_id)), [drives]);
  const pendingDrives = useMemo(
    () => discovered.shared_drives.filter((sd) => !existingDriveIds.has(sd.id)),
    [discovered.shared_drives, existingDriveIds]
  );
  const isBusy = addingAll || addingDriveIds.size > 0 || removingDriveIds.size > 0;

  const handleAddAll = async () => {
    if (
      addingAllRef.current ||
      addingDriveIdsRef.current.size > 0 ||
      removingDriveIdsRef.current.size > 0 ||
      pendingDrives.length === 0
    ) {
      return;
    }
    addingAllRef.current = true;
    setAddingAll(true);
    let added = 0;
    let failed = 0;
    let lastError = '';
    try {
      for (const sd of pendingDrives) {
        if (!mountedRef.current) break;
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
      if (!mountedRef.current) return;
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
        if (mountedRef.current) {
          notify('error', getErrorMessage(e));
        }
      }
    } finally {
      addingAllRef.current = false;
      if (mountedRef.current) {
        setAddingAll(false);
      }
    }
  };

  const handleAddSingle = async (sd: { id: string; name: string }) => {
    if (
      addingAllRef.current ||
      addingDriveIdsRef.current.has(sd.id) ||
      removingDriveIdsRef.current.has(sd.id)
    ) {
      return;
    }
    addingDriveIdsRef.current.add(sd.id);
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
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      addingDriveIdsRef.current.delete(sd.id);
      if (mountedRef.current) {
        setAddingDriveIds((prev) => {
          const next = new Set(prev);
          next.delete(sd.id);
          return next;
        });
      }
    }
  };

  const handleRemoveDrive = async (sd: { id: string; name: string }) => {
    if (addingAllRef.current || removingDriveIdsRef.current.has(sd.id)) {
      return;
    }
    removingDriveIdsRef.current.add(sd.id);
    try {
      if (
        !(await confirmDialog({
          title: '移除共享盘',
          message: `确认移除共享盘「${sd.name}」？`,
          confirmLabel: '确认移除',
        }))
      ) {
        return;
      }
      if (!mountedRef.current) return;
      setRemovingDriveIds((prev) => {
        const next = new Set(prev);
        next.add(sd.id);
        return next;
      });
      await drivesApi.deleteDrive(sd.id);
      if (!mountedRef.current) return;
      notify('info', `已移除共享盘「${sd.name}」`);
      await refreshAccountsDomain();
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      removingDriveIdsRef.current.delete(sd.id);
      if (mountedRef.current) {
        setRemovingDriveIds((prev) => {
          const next = new Set(prev);
          next.delete(sd.id);
          return next;
        });
      }
    }
  };

  return (
    <Modal
      open={open}
      title={`可访问共享盘 - ${discovered.email} (${discovered.shared_drives.length})`}
      widthCls="max-w-2xl"
      busy={isBusy}
      onClose={() => !isBusy && onClose()}
      footer={
        <button
          type="button"
          disabled={isBusy || pendingDrives.length === 0}
          aria-busy={addingAll || undefined}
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
          {discovered.shared_drives.length === 0 ? (
            <tr>
              <td colSpan={3} className="py-8 text-center text-xs text-ink-muted">
                当前账号未发现可访问的共享盘
              </td>
            </tr>
          ) : (
            discovered.shared_drives.map((sd) => {
              const exists = existingDriveIds.has(sd.id);
              const isAdding = addingDriveIds.has(sd.id);
              const isRemoving = removingDriveIds.has(sd.id);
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
                          disabled={addingAll || isRemoving}
                          aria-busy={isRemoving || undefined}
                          onClick={() => void handleRemoveDrive(sd)}
                          className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 text-xs text-ink-muted hover:text-red-600 dark:hover:text-red-400 transition-colors disabled:opacity-50"
                        >
                          {isRemoving ? '移除中...' : '移除'}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={addingAll || isAdding}
                        aria-busy={isAdding || undefined}
                        onClick={() => void handleAddSingle(sd)}
                        className={btnSecondaryCls}
                      >
                        {isAdding ? '添加中...' : '添加'}
                      </button>
                    )}
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </ScrollableTable>
    </Modal>
  );
}
