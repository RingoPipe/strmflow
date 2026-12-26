import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ActiveJob } from '../../types/common';
import { authApi } from '../../api/auth';
import { triggerJobPoll } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';

const PENDING_JOB_TTL_MS = 15_000;

export function useDriveJobs({ activeJobs }: { activeJobs: ActiveJob[] }) {
  const confirmDialog = useConfirm();
  const [pendingJobs, setPendingJobs] = useState<
    Record<string, { label: string; startedAt: number }>
  >({});
  const inFlightControlRef = useRef<Set<string>>(new Set());
  const isMountedRef = useRef(true);

  useEffect(() => {
    isMountedRef.current = true;
    const inFlight = inFlightControlRef.current;
    return () => {
      isMountedRef.current = false;
      inFlight.clear();
    };
  }, []);

  const driveActiveJobs = useMemo(
    () =>
      (Array.isArray(activeJobs) ? activeJobs : []).filter(
        (j) =>
          Boolean(j) &&
          (j.kind === 'tree_pull' || j.kind === 'drive_inc' || j.kind === 'drive_dedupe')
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
      const now = Date.now();
      let changed = false;
      const next = { ...prev };
      for (const did of keys) {
        const startedAt = prev[did].startedAt;
        if (
          driveJobById.has(did) ||
          !Number.isFinite(startedAt) ||
          now - startedAt >= PENDING_JOB_TTL_MS
        ) {
          delete next[did];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [driveJobById]);

  useEffect(() => {
    const entries = Object.entries(pendingJobs);
    if (entries.length === 0) return;

    const now = Date.now();
    let minDelay = Number.POSITIVE_INFINITY;
    for (const [, info] of entries) {
      const remaining = Number.isFinite(info.startedAt)
        ? PENDING_JOB_TTL_MS - (now - info.startedAt)
        : 0;
      if (remaining < minDelay) {
        minDelay = remaining;
      }
    }

    const delay = Number.isFinite(minDelay) ? Math.max(0, minDelay) : 0;
    const timer = setTimeout(() => {
      setPendingJobs((prev) => {
        const keys = Object.keys(prev);
        if (keys.length === 0) return prev;
        const cutoff = Date.now();
        let changed = false;
        const next = { ...prev };
        for (const did of keys) {
          const startedAt = prev[did].startedAt;
          if (!Number.isFinite(startedAt) || cutoff - startedAt >= PENDING_JOB_TTL_MS) {
            delete next[did];
            changed = true;
          }
        }
        return changed ? next : prev;
      });
    }, delay);

    return () => clearTimeout(timer);
  }, [pendingJobs]);

  const controlDriveJob = useCallback(
    async (job: ActiveJob, action: 'pause' | 'resume' | 'cancel') => {
      if (!job?.id || inFlightControlRef.current.has(job.id)) return;
      inFlightControlRef.current.add(job.id);
      try {
        if (action === 'cancel') {
          const confirmed = await confirmDialog({
            title: '停止网盘任务',
            message: `确认停止「${job.target_name}」的${job.action_label}？\n停止后原有目录树与游标保持不变。`,
            confirmLabel: '确认停止',
          });
          if (!confirmed || !isMountedRef.current) {
            return;
          }
        }
        if (action === 'pause') {
          await authApi.pauseJob(job.id);
          if (isMountedRef.current) {
            notify('info', `已暂停「${job.target_name}」`);
          }
        } else if (action === 'resume') {
          await authApi.resumeJob(job.id);
          if (isMountedRef.current) {
            notify('info', `已继续「${job.target_name}」`);
          }
        } else {
          await authApi.cancelJob(job.id);
          if (isMountedRef.current) {
            notify('info', `正在安全停止「${job.target_name}」...`);
          }
        }
        if (isMountedRef.current) {
          triggerJobPoll();
        }
      } catch (e: unknown) {
        if (isMountedRef.current) {
          notify('error', getErrorMessage(e));
        }
      } finally {
        inFlightControlRef.current.delete(job.id);
      }
    },
    [confirmDialog]
  );

  return {
    pendingJobs,
    setPendingJobs,
    driveActiveJobs,
    driveJobById,
    controlDriveJob,
  };
}
