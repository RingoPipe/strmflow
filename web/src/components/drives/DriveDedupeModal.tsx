import { useMemo, useRef } from 'react';
import type { DriveDedupeOptions } from '../../types/drives';
import { Modal } from '../ui/Modal';
import { DriveDedupeReportCard } from './DriveDedupeReportCard';
import { resolveDedupeWriteAccess } from './dedupeWriteAccess';
import type { DriveTreeController } from './useDriveTree';
import { DriveDedupeActiveJobBanner } from './drive-dedupe/DriveDedupeActiveJobBanner';
import { DriveDedupeModalFooter } from './drive-dedupe/DriveDedupeModalFooter';
import { DriveDedupeOptionsForm } from './drive-dedupe/DriveDedupeOptionsForm';
import { computeDedupeJobPercent, findActiveDedupeJob } from './drive-dedupe/dedupeModalOptions';

export function DriveDedupeModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    drives,
    accounts,
    pools,
    accountDriveRoles,
    activeJobs,
    dupDriveId,
    showDedupeModal,
    setShowDedupeModal,
    dedupeOpts,
    setDedupeOpts,
    runningDedupe,
    dedupeReport,
    setDedupeReport,
    openEditDriveModal,
    controlDriveJob,
    runDedupeAction,
  } = ctrl;

  const dupDrv = useMemo(
    () => (showDedupeModal ? drives.find((d) => d.drive_id === dupDriveId) : undefined),
    [showDedupeModal, drives, dupDriveId]
  );

  const writeAccess = useMemo(
    () =>
      showDedupeModal
        ? resolveDedupeWriteAccess({
            dupDriveId,
            dupDrv,
            writePoolId: dedupeOpts.write_pool_id,
            accounts,
            pools,
            accountDriveRoles,
          })
        : null,
    [
      showDedupeModal,
      dupDriveId,
      dupDrv,
      dedupeOpts.write_pool_id,
      accounts,
      pools,
      accountDriveRoles,
    ]
  );

  const poolOptionSummaries = useMemo(
    () =>
      showDedupeModal && writeAccess
        ? pools.map((pool) => ({
            pool,
            summary: writeAccess.summarizePool(pool),
          }))
        : [],
    [showDedupeModal, pools, writeAccess]
  );

  const lastSnapshotRef = useRef<{
    dupDrv: typeof dupDrv;
    writeAccess: NonNullable<typeof writeAccess>;
    poolOptionSummaries: typeof poolOptionSummaries;
  } | null>(null);
  if (showDedupeModal && writeAccess) {
    lastSnapshotRef.current = { dupDrv, writeAccess, poolOptionSummaries };
  }
  const snapshot =
    showDedupeModal && writeAccess
      ? { dupDrv, writeAccess, poolOptionSummaries }
      : lastSnapshotRef.current;

  if (!snapshot) return null;

  const {
    dupDrv: activeDupDrv,
    writeAccess: activeWriteAccess,
    poolOptionSummaries: activePoolOptionSummaries,
  } = snapshot;
  const { effectiveWritableCount, writeSourceDesc, dedupeWriteBlocked } = activeWriteAccess;

  const activeDedupeJob = findActiveDedupeJob(activeJobs, dupDriveId);
  const dedupeJobPct = computeDedupeJobPercent(activeDedupeJob);

  const handleClose = () => setShowDedupeModal(false);

  const handleRebindWriteAccount = () => {
    setShowDedupeModal(false);
    if (activeDupDrv) openEditDriveModal(activeDupDrv);
  };

  const handleChangeOptsAndResetReport = (patch: Partial<DriveDedupeOptions>) => {
    setDedupeReport(null);
    setDedupeOpts({ ...dedupeOpts, ...patch });
  };

  const handleChangeOpts = (patch: Partial<DriveDedupeOptions>) => {
    setDedupeOpts({ ...dedupeOpts, ...patch });
  };

  return (
    <Modal
      open={showDedupeModal && Boolean(writeAccess)}
      title="一键整合（合并同名目录 / 去重 / 清理空项）"
      widthCls="max-w-3xl"
      onClose={handleClose}
      footer={
        <DriveDedupeModalFooter
          activeDedupeJob={activeDedupeJob}
          dedupeJobPct={dedupeJobPct}
          dedupeWriteBlocked={dedupeWriteBlocked}
          writeSourceDesc={writeSourceDesc}
          dedupeReport={dedupeReport}
          runningDedupe={runningDedupe}
          onClose={handleClose}
          onRebindWriteAccount={handleRebindWriteAccount}
          onRunDryRun={() => runDedupeAction(true)}
          onRunExecute={() => runDedupeAction(false)}
        />
      }
    >
      <div className="space-y-3">
        {activeDedupeJob && (
          <DriveDedupeActiveJobBanner
            job={activeDedupeJob}
            progressPct={dedupeJobPct}
            onCancel={(job) => void controlDriveJob(job, 'cancel')}
          />
        )}

        <DriveDedupeOptionsForm
          dedupeOpts={dedupeOpts}
          effectiveWritableCount={effectiveWritableCount}
          writeSourceDesc={writeSourceDesc}
          dedupeWriteBlocked={dedupeWriteBlocked}
          poolOptionSummaries={activePoolOptionSummaries}
          onChangeOptsAndResetReport={handleChangeOptsAndResetReport}
          onChangeOpts={handleChangeOpts}
        />

        {dedupeReport && <DriveDedupeReportCard report={dedupeReport} />}
      </div>
    </Modal>
  );
}
