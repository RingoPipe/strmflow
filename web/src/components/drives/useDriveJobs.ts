import { useEffect, useMemo, useState } from 'react';
import type { ActiveJob } from '../../types/common';
import { authApi } from '../../api/auth';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';

export function useDriveJobs({ activeJobs }: { activeJobs: ActiveJob[] }) {
  const confirmDialog = useConfirm();
  const [pendingJobs, setPendingJobs] = useState<
    Record<string, { label: string; startedAt: number }>
  >({});

  const driveActiveJobs = useMemo(
    () =>
      activeJobs.filter(
        (j) => j.kind === 'tree_pull' || j.kind === 'drive_inc' || j.kind === 'drive_dedupe'
      ),
    [activeJobs]
  );

  const driveJobById = useMemo(() => {
    const jobPriority = (kind: string) =>
      kind === 'tree_pull' ? 3 : kind === 'drive_dedupe' ? 2 : 1;
    const map = new Map<string, ActiveJob>();
    for (const j of driveActiveJobs) {
      const existing = map.get(j.target_id);
      if (!existing || jobPriority(j.kind) >= jobPriority(existing.kind)) {
        map.set(j.target_id, j);
      }
    }
    return map;
  }, [driveActiveJobs]);

  useEffect(() => {
    setPendingJobs((prev) => {
      const keys = Object.keys(prev);
      if (keys.length === 0) return prev;
      let changed = false;
      const next = { ...prev };
      for (const did of keys) {
        if (driveJobById.has(did) || Date.now() - prev[did].startedAt > 15000) {
          delete next[did];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [driveJobById]);

  const controlDriveJob = async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
    if (action === 'cancel') {
      if (
        !(await confirmDialog({
          title: '停止网盘任务',
          message: `确认停止「${job.target_name}」的${job.action_label}？\n停止后原有目录树与游标保持不变。`,
          confirmLabel: '确认停止',
        }))
      ) {
        return;
      }
    }
    try {
      if (action === 'pause') {
        await authApi.pauseJob(job.id);
        notify('info', `已暂停「${job.target_name}」`);
      } else if (action === 'resume') {
        await authApi.resumeJob(job.id);
        notify('info', `已继续「${job.target_name}」`);
      } else {
        await authApi.cancelJob(job.id);
        notify('info', `正在安全停止「${job.target_name}」...`);
      }
      triggerJobPoll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  return {
    pendingJobs,
    setPendingJobs,
    driveActiveJobs,
    driveJobById,
    controlDriveJob,
  };
}
