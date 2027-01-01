import { useEffect, useRef } from 'react';
import { drivesApi } from '../../../api/drives';
import { getTasksSnapshot } from '../../../stores/appDomainsStore';
import type { DriveRecord } from '../../../types/drives';
import { getErrorMessage } from '../../../utils/error';
import { runMutation } from '../../../utils/runMutation';
import { useConfirm } from '../../ui/confirmContext';
import type { DriveTreeController } from '../useDriveTree';
import type { DriveRowActionHandlers } from './driveListTypes';

export function useDriveRowActions(ctrl: DriveTreeController): DriveRowActionHandlers {
  const confirmDialog = useConfirm();
  const inFlightActionsRef = useRef<Set<string>>(new Set());
  const isMountedRef = useRef(true);

  useEffect(() => {
    isMountedRef.current = true;
    const inFlight = inFlightActionsRef.current;
    return () => {
      isMountedRef.current = false;
      inFlight.clear();
    };
  }, []);

  const {
    onRefreshAll,
    triggerJobPoll,
    scheduleJobPoll,
    notify,
    setPendingJobs,
    setSelectedMap,
    openEditDriveModal,
    browseDrive,
    loadDuplicates,
    controlDriveJob,
  } = ctrl;

  const onBrowse = (drive: DriveRecord) => {
    setSelectedMap({});
    void browseDrive(drive);
  };

  const onIncrementalSync = async (drive: DriveRecord) => {
    const actionKey = `inc:${drive.drive_id}`;
    if (inFlightActionsRef.current.has(actionKey)) return;
    inFlightActionsRef.current.add(actionKey);

    const startedAt = Date.now();
    setPendingJobs((prev) => ({
      ...prev,
      [drive.drive_id]: { label: '增量同步', startedAt },
    }));
    scheduleJobPoll(150);
    try {
      const res = await drivesApi.runDriveIncremental(drive.drive_id, false);
      const taskCount = Array.isArray(res) ? res.length : 0;
      notify('success', `增量完成，触发 ${taskCount} 个任务`);
      await onRefreshAll(['tasks', 'approvals']);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      inFlightActionsRef.current.delete(actionKey);
      if (isMountedRef.current) {
        setPendingJobs((prev) => {
          if (prev[drive.drive_id]?.startedAt !== startedAt) {
            return prev;
          }
          const next = { ...prev };
          delete next[drive.drive_id];
          return next;
        });
      }
      triggerJobPoll();
    }
  };

  const onFullTreePull = async (drive: DriveRecord) => {
    const actionKey = `pull:${drive.drive_id}`;
    if (inFlightActionsRef.current.has(actionKey)) return;
    inFlightActionsRef.current.add(actionKey);

    try {
      const confirmed = await confirmDialog({
        title: '全量拉取目录树',
        message: `确认全量重新拉取「${drive.drive_name}」目录树？`,
        confirmLabel: '确认拉取',
        danger: false,
      });
      if (!confirmed || !isMountedRef.current) {
        return;
      }
      const startedAt = Date.now();
      setPendingJobs((prev) => ({
        ...prev,
        [drive.drive_id]: { label: '全量拉取目录树', startedAt },
      }));
      try {
        const res = await drivesApi.pullTree(drive.drive_id);
        notify('info', res?.message || '已触发全量拉取目录树');
        if (isMountedRef.current) {
          scheduleJobPoll(150, 800);
        }
      } catch (e: unknown) {
        if (isMountedRef.current) {
          setPendingJobs((prev) => {
            if (prev[drive.drive_id]?.startedAt !== startedAt) {
              return prev;
            }
            const next = { ...prev };
            delete next[drive.drive_id];
            return next;
          });
        }
        notify('error', getErrorMessage(e));
      }
    } finally {
      inFlightActionsRef.current.delete(actionKey);
    }
  };

  const onToggleWatch = async (drive: DriveRecord, hasWatch: boolean) => {
    const actionKey = `watch:${drive.drive_id}`;
    if (inFlightActionsRef.current.has(actionKey)) return;
    inFlightActionsRef.current.add(actionKey);

    try {
      if (hasWatch) {
        await drivesApi.stopWatch(drive.drive_id);
        notify('info', '已停用 Push');
      } else {
        await drivesApi.registerWatch(drive.drive_id);
        notify('success', '已注册 Push');
      }
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      inFlightActionsRef.current.delete(actionKey);
    }
  };

  const onDeleteDrive = async (drive: DriveRecord) => {
    const actionKey = `delete:${drive.drive_id}`;
    if (inFlightActionsRef.current.has(actionKey)) return;
    inFlightActionsRef.current.add(actionKey);

    try {
      const boundTasks = getTasksSnapshot().filter((t) => t.drive_id === drive.drive_id);
      const hasBoundTasks = boundTasks.length > 0;
      const previewNames = boundTasks
        .slice(0, 5)
        .map((t) => `「${t.name || t.id}」`)
        .join('、');
      const taskSummary =
        boundTasks.length > 5 ? `${previewNames} 等共 ${boundTasks.length} 个` : previewNames;
      const message = hasBoundTasks
        ? `移除网盘「${drive.drive_name}」将同时永久删除绑定的 ${boundTasks.length} 个同步任务（${taskSummary}）！\n\n若为更换新盘，请先编辑任务切换目标网盘，再删除旧盘。确认继续移除？`
        : `确认移除网盘「${drive.drive_name}」？`;

      const confirmed = await confirmDialog({
        title: '移除网盘',
        message,
        confirmLabel: hasBoundTasks ? '确认移除网盘与任务' : '确认移除',
        danger: hasBoundTasks,
      });
      if (!confirmed || !isMountedRef.current) {
        return;
      }
      await runMutation(async () => {
        await drivesApi.deleteDrive(drive.drive_id);
        await onRefreshAll(hasBoundTasks ? ['accounts', 'tasks', 'approvals'] : ['accounts']);
      }, notify);
    } finally {
      inFlightActionsRef.current.delete(actionKey);
    }
  };

  return {
    onBrowse,
    onIncrementalSync,
    onFullTreePull,
    onToggleWatch,
    onLoadDuplicates: loadDuplicates,
    onEditDrive: openEditDriveModal,
    onDeleteDrive,
    onControlJob: controlDriveJob,
  };
}
