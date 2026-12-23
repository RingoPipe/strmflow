import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { selectCls } from '../../ui/styles';

interface DirectDriveRevokeStageProps {
  oauthAccounts: GoogleAccount[];
  sharedDrives: DriveRecord[];
  driveAdminId: string;
  selectedDriveIds: string[];
  onDriveAdminChange: (nextId: string) => void;
  onSelectedDriveIdsChange: (nextIds: string[]) => void;
  onResetReport: () => void;
}

export function DirectDriveRevokeStage({
  oauthAccounts,
  sharedDrives,
  driveAdminId,
  selectedDriveIds,
  onDriveAdminChange,
  onSelectedDriveIdsChange,
  onResetReport,
}: DirectDriveRevokeStageProps) {
  return (
    <div className="space-y-2">
      <select
        aria-label="共享盘管理员"
        value={driveAdminId}
        onChange={(e) => {
          onDriveAdminChange(e.target.value);
          onResetReport();
        }}
        className={`${selectCls} lg:h-8 text-xs`}
      >
        <option value="">-- 选择共享盘管理员 --</option>
        {oauthAccounts.map((a) => (
          <option key={a.id} value={a.id}>
            {a.name} ({a.email}){a.read_only_lock ? ' [只读锁]' : ''}
          </option>
        ))}
      </select>
      <div className="flex flex-wrap gap-1.5">
        {sharedDrives.map((d) => {
          const checked = selectedDriveIds.includes(d.drive_id);
          return (
            <label
              key={d.drive_id}
              className="inline-flex items-center gap-1 rounded border border-border-default px-2 py-0.5 text-[11px] cursor-pointer"
            >
              <input
                type="checkbox"
                checked={checked}
                onChange={(e) => {
                  onSelectedDriveIdsChange(
                    e.target.checked
                      ? [...selectedDriveIds, d.drive_id]
                      : selectedDriveIds.filter((x) => x !== d.drive_id)
                  );
                  onResetReport();
                }}
              />
              {d.drive_name}
            </label>
          );
        })}
      </div>
    </div>
  );
}
