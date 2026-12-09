import { DriveActiveJobsBanner } from './DriveActiveJobsBanner';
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

  return (
    <div className="space-y-3">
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
