import { FormRow } from '../../ui/FormControls';
import { DriveCheckStatusBadge } from './DriveCheckStatusBadge';
import { useSaAuthContext } from './saAuthContext';

export function WizardDriveTargetList() {
  const { teamDrives, value, fieldErrors, state } = useSaAuthContext();
  const { selectedDriveIds } = value;
  const { toggleDrive: onToggleDrive, driveCheckMap } = state;

  return (
    <FormRow label="目标共享盘" error={fieldErrors.selectedDriveIds} group>
      {teamDrives.length === 0 ? (
        <div className="text-xs text-ink-muted">
          暂无已添加的共享盘，请先在「账号列表」扫描并添加共享盘。
        </div>
      ) : (
        <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
          {teamDrives.map((d) => {
            const checked = selectedDriveIds.includes(d.drive_id);
            const chk = driveCheckMap.get(d.drive_id);
            return (
              <label
                key={d.drive_id}
                className={`flex items-start gap-2.5 rounded-lg border px-3 py-2 cursor-pointer transition-colors ${
                  checked
                    ? 'border-border-strong bg-surface-subtle sf-row-selected'
                    : 'border-border-default hover:bg-surface-subtle/50'
                }`}
              >
                <input
                  type="checkbox"
                  checked={checked}
                  onChange={() => onToggleDrive(d.drive_id)}
                  className="mt-0.5 rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
                />
                <div className="flex-1 min-w-0 space-y-0.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-semibold text-slate-900 dark:text-zinc-100 truncate">
                      {d.drive_name}
                    </span>
                    {chk && <DriveCheckStatusBadge check={chk} />}
                  </div>
                  <div className="text-[11px] font-mono text-ink-muted truncate">
                    {d.drive_id}
                    {chk && !chk.error && (
                      <span className="ml-2 text-ink-muted">
                        (群组 {chk.group_members} · 直加SA {chk.direct_sa_members} · 剩{' '}
                        {chk.remaining_slots} 名额)
                      </span>
                    )}
                  </div>
                </div>
              </label>
            );
          })}
        </div>
      )}
    </FormRow>
  );
}
