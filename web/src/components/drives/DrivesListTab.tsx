import { useMemo } from 'react';
import { MetricStrip, MetricStripCell, StatusDotLabel } from '../ui/PrecisionPrimitives';
import { RingGauge } from '../ui/RingGauge';
import { DriveActiveJobsBanner } from './DriveActiveJobsBanner';
import { toSafeNonNegativeInt } from './driveHelpers';
import { DrivesListTable } from './list/DrivesListTable';
import { useDriveRowActions } from './list/useDriveRowActions';
import type { DriveTreeController } from './useDriveTree';

export function DrivesListTab({ ctrl }: { ctrl: DriveTreeController }) {
  const actions = useDriveRowActions(ctrl);
  const {
    drives,
    accounts,
    pools,
    jobsFetchedAt,
    pendingJobs,
    controlDriveJob,
    driveActiveJobs,
    driveJobById,
  } = ctrl;

  const stats = useMemo(() => {
    const totalNodes = drives.reduce((sum, d) => sum + toSafeNonNegativeInt(d.total_nodes), 0);
    const activeWatches = drives.filter((d) => Boolean(d.watch_channel_id)).length;
    const teamDrives = drives.filter((d) => d.is_team_drive).length;
    const pooledDrives = drives.filter((d) => Boolean(d.pool_id)).length;
    const watchPct = drives.length === 0 ? 0 : Math.round((activeWatches / drives.length) * 100);
    return { totalNodes, activeWatches, teamDrives, pooledDrives, watchPct };
  }, [drives]);

  return (
    <div className="space-y-4">
      <MetricStrip columns={4}>
        <MetricStripCell
          label="已接入网盘"
          value={drives.length}
          sub={`共享盘 ${stats.teamDrives} · 个人盘 ${drives.length - stats.teamDrives}`}
        />
        <MetricStripCell
          label="已索引目录节点"
          value={stats.totalNodes.toLocaleString()}
          sub="SQLite 本地树"
        />
        <MetricStripCell
          label="Push 实时监听"
          value={
            <>
              {stats.activeWatches}
              <span className="text-xs font-normal text-ink-muted">/{drives.length}</span>
            </>
          }
          right={
            <span className="inline-flex items-center gap-1.5">
              <StatusDotLabel
                tone={stats.activeWatches > 0 ? 'good' : 'neutral'}
                pulse={stats.activeWatches > 0}
                label={stats.activeWatches > 0 ? '监听中' : '未启用'}
              />
              <RingGauge
                percent={stats.watchPct}
                size={18}
                tone={stats.activeWatches > 0 ? 'good' : 'neutral'}
                title={`Push 覆盖率 ${stats.watchPct}%`}
              />
            </span>
          }
        />
        <MetricStripCell
          label="号池并发绑定"
          value={
            <>
              {stats.pooledDrives}
              <span className="text-xs font-normal text-ink-muted">/{drives.length}</span>
            </>
          }
          sub={`${pools.length} 个可用号池`}
        />
      </MetricStrip>

      <DriveActiveJobsBanner
        drives={drives}
        driveActiveJobs={driveActiveJobs}
        driveJobById={driveJobById}
        pendingJobs={pendingJobs}
        jobsFetchedAt={jobsFetchedAt}
        controlDriveJob={controlDriveJob}
      />

      <DrivesListTable
        drives={drives}
        accounts={accounts}
        pools={pools}
        driveJobById={driveJobById}
        pendingJobs={pendingJobs}
        jobsFetchedAt={jobsFetchedAt}
        actions={actions}
      />
    </div>
  );
}
