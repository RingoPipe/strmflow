import React, { useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { getErrorMessage } from '../../utils/error';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { AddDriveFormFields } from './add-drive/AddDriveFormFields';
import {
  isAddDriveDirty,
  validateAddDriveDraft,
  type AddDriveDraft,
  type AddDriveField,
} from './add-drive/addDriveForm';
import { createDefaultNewDrive, type DriveTreeController } from './useDriveTree';

export function AddDriveModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    onRefreshAll,
    notify,
    showAddModal,
    setShowAddModal,
    newDrive,
    setNewDrive,
    closeAddDriveModal,
  } = ctrl;

  const formRef = useRef<HTMLFormElement | null>(null);
  const {
    errors: fieldErrors,
    validate,
    clearError,
    clearAll,
  } = useFieldErrors<AddDriveField>(formRef);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const submittingRef = useRef(false);

  const defaultAccountId = accounts[0]?.id || '';
  const isDirty = isAddDriveDirty(showAddModal, newDrive, defaultAccountId);

  const handleValidatedFieldChange = (field: AddDriveField, next: AddDriveDraft) => {
    clearError(field);
    setSubmitError(null);
    setNewDrive(next);
  };

  const closeAndReset = () => {
    clearAll();
    setSubmitError(null);
    if (closeAddDriveModal) {
      closeAddDriveModal();
    } else {
      setShowAddModal(false);
      setNewDrive(createDefaultNewDrive(defaultAccountId));
    }
  };

  const handleSubmit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (submittingRef.current) return;
    setSubmitError(null);
    if (!validate(validateAddDriveDraft(newDrive))) return;

    submittingRef.current = true;
    setSubmitting(true);
    try {
      const payload =
        newDrive.provider_type === 'open_list'
          ? {
              drive_id: newDrive.drive_id.trim(),
              account_id: '',
              watch_account_id: '',
              drive_name: newDrive.drive_name.trim(),
              remark: newDrive.remark.trim(),
              is_team_drive: false,
              provider_type: 'open_list' as const,
              provider_config_json: JSON.stringify(newDrive.openlist_config),
            }
          : {
              drive_id: newDrive.drive_id.trim(),
              account_id: newDrive.account_id,
              watch_account_id: newDrive.watch_account_id,
              drive_name: newDrive.drive_name.trim(),
              remark: newDrive.remark.trim(),
              is_team_drive: newDrive.is_team_drive,
            };
      await drivesApi.saveDrive(payload);
      closeAndReset();
      notify('success', '已添加网盘');
      await onRefreshAll();
    } catch (err: unknown) {
      setSubmitError(getErrorMessage(err));
    } finally {
      submittingRef.current = false;
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={showAddModal}
      title="手动添加网盘"
      widthCls="max-w-lg"
      dirty={isDirty}
      busy={submitting}
      error={submitError}
      onClose={() => !submitting && closeAndReset()}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="button"
            disabled={submitting}
            onClick={() => void handleSubmit()}
            className={btnPrimaryCls}
          >
            {submitting ? '提交中...' : '确定'}
          </button>
        </>
      )}
    >
      <form ref={formRef} noValidate onSubmit={(e) => void handleSubmit(e)}>
        <AddDriveFormFields
          accounts={accounts}
          newDrive={newDrive}
          fieldErrors={fieldErrors}
          onChange={setNewDrive}
          onValidatedFieldChange={handleValidatedFieldChange}
        />
      </form>
    </Modal>
  );
}
