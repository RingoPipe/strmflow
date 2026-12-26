import React, { useEffect, useId, useRef, useState } from 'react';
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
import { sanitizeOpenListConfig } from './driveHelpers';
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

  const formId = useId();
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
  const isMountedRef = useRef(true);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  const defaultAccountId = accounts[0]?.id || '';
  const isDirty = isAddDriveDirty(showAddModal, newDrive, defaultAccountId);

  const handleValidatedFieldChange = (field: AddDriveField, next: AddDriveDraft) => {
    clearError(field);
    setSubmitError(null);
    setNewDrive(next);
  };

  const handleClearErrors = () => {
    clearAll();
    setSubmitError(null);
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
              provider_config_json: JSON.stringify(
                sanitizeOpenListConfig(newDrive.openlist_config)
              ),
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
      if (isMountedRef.current) {
        closeAndReset();
      }
      notify('success', '已添加网盘');
      await onRefreshAll();
    } catch (err: unknown) {
      if (isMountedRef.current) {
        setSubmitError(getErrorMessage(err));
      }
    } finally {
      submittingRef.current = false;
      if (isMountedRef.current) {
        setSubmitting(false);
      }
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
            type="submit"
            form={formId}
            disabled={submitting}
            aria-busy={submitting || undefined}
            className={btnPrimaryCls}
          >
            {submitting ? '提交中...' : '确定'}
          </button>
        </>
      )}
    >
      <form id={formId} ref={formRef} noValidate onSubmit={(e) => void handleSubmit(e)}>
        <AddDriveFormFields
          accounts={accounts}
          newDrive={newDrive}
          fieldErrors={fieldErrors}
          onChange={setNewDrive}
          onValidatedFieldChange={handleValidatedFieldChange}
          onClearErrors={handleClearErrors}
        />
        <button type="submit" tabIndex={-1} aria-hidden="true" className="hidden" />
      </form>
    </Modal>
  );
}
