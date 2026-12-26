import { AlertTriangle } from 'lucide-react';
import { FieldInput, FormRow } from '../../ui/FormControls';
import { inputCls } from '../../ui/styles';
import { isDriveNameChanged, type EditDriveDraft } from './editDriveForm';

interface EditDriveIdentityFieldsProps {
  editDrive: EditDriveDraft;
  driveNameError?: string;
  onChange: (next: EditDriveDraft) => void;
}

export function EditDriveIdentityFields({
  editDrive,
  driveNameError,
  onChange,
}: EditDriveIdentityFieldsProps) {
  return (
    <>
      <FormRow
        label="网盘名称"
        required
        error={driveNameError}
        tip="作目录树根节点名，修改后请核对任务路径"
      >
        <FieldInput
          value={editDrive.drive_name}
          onChange={(e) => onChange({ ...editDrive, drive_name: e.target.value })}
          className={inputCls}
        />
        {isDriveNameChanged(editDrive) && (
          <p role="status" className="mt-1.5 flex items-center gap-1 text-[11px] text-ink-warning">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            即将更改网盘根节点名：请同步确认同步任务和 Rclone 映射前缀是否受影响。
          </p>
        )}
      </FormRow>
      <FormRow label="备注说明">
        <FieldInput
          value={editDrive.remark}
          onChange={(e) => onChange({ ...editDrive, remark: e.target.value })}
          className={inputCls}
        />
      </FormRow>
    </>
  );
}
