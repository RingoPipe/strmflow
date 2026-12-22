import type React from 'react';
import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { selectCls } from '../../ui/styles';

interface PoolDriveRevokeStageProps {
  oauthAccounts: GoogleAccount[];
  sharedDrives: DriveRecord[];
  driveAdminId: string;
  selectedDriveIds: string[];
  driveAdminError?: string;
  selectedDriveIdsError?: string;
  onDriveAdminChange: (nextId: string) => void;
  onSelectedDriveIdsChange: (next: React.SetStateAction<string[]>) => void;
  onResetReport: () => void;
}

export function PoolDriveRevokeStage({
  oauthAccounts,
  sharedDrives,
  driveAdminId,
  selectedDriveIds,
  driveAdminError,
  selectedDriveIdsError,
  onDriveAdminChange,
  onSelectedDriveIdsChange,
  onResetReport,
}: PoolDriveRevokeStageProps) {
  return (
    <div className="space-y-2.5">
      <FormRow label="共享盘管理员" required error={driveAdminError}>
        <FieldSelect
          value={driveAdminId}
          onChange={(e) => {
            onDriveAdminChange(e.target.value);
            onResetReport();
          }}
          className={selectCls}
        >
          <option value="">-- 请选择共享盘管理员 OAuth 账号 --</option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name} ({a.email})
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow label="目标共享盘" error={selectedDriveIdsError} group>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
          {sharedDrives.map((d) => {
            const checked = selectedDriveIds.includes(d.drive_id);
            return (
              <label
                key={d.drive_id}
                className="flex items-center gap-2 rounded border border-border-default px-2.5 py-1.5 text-xs cursor-pointer"
              >
                <input
                  type="checkbox"
                  checked={checked}
                  onChange={() => {
                    onResetReport();
                    onSelectedDriveIdsChange((prev) =>
                      prev.includes(d.drive_id)
                        ? prev.filter((x) => x !== d.drive_id)
                        : [...prev, d.drive_id]
                    );
                  }}
                />
                <span className="truncate">{d.drive_name}</span>
              </label>
            );
          })}
        </div>
      </FormRow>
    </div>
  );
}
