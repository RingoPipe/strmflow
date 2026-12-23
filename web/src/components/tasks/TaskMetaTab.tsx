import type { AccountPool, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import { resolveCarrierSummary } from '../../utils/streamCalibration';
import { TaskMetaDownloadSection } from './task-meta/TaskMetaDownloadSection';
import { TaskMetaPolicySection } from './task-meta/TaskMetaPolicySection';
import { TaskMetaPresetsRow } from './task-meta/TaskMetaPresetsRow';

export function TaskMetaTab({
  editing,
  drives,
  pools,
  accounts,
  onChange,
}: {
  editing: SyncTask;
  drives: DriveRecord[];
  pools: AccountPool[];
  accounts: GoogleAccount[];
  onChange: (next: SyncTask) => void;
}) {
  const drv = drives.find((d) => d.drive_id === editing.drive_id);
  const carrier = resolveCarrierSummary(drv?.pool_id, drv?.account_id, pools, accounts);

  return (
    <div className="space-y-1">
      <TaskMetaPresetsRow editing={editing} onChange={onChange} />
      <TaskMetaDownloadSection editing={editing} carrier={carrier} onChange={onChange} />
      <TaskMetaPolicySection editing={editing} onChange={onChange} />
    </div>
  );
}
