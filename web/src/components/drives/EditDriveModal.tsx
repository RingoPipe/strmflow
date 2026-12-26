import React, { useEffect, useId, useRef } from 'react';
import { drivesApi } from '../../api/drives';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { getErrorMessage } from '../../utils/error';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { EditDriveAccountFields } from './edit-drive/EditDriveAccountFields';
import {
  buildUpdateDrivePayload,
  isEditDriveDirty,
  reconcileEditDriveFieldErrors,
  validateEditDriveDraft,
  type EditDriveDraft,
} from './edit-drive/editDriveForm';
import { EditDriveIdentityFields } from './edit-drive/EditDriveIdentityFields';
import { EditDriveStreamPolicySection } from './edit-drive/EditDriveStreamPolicySection';
import { OpenListConfigFields } from './OpenListConfigFields';
import type { DriveTreeController } from './useDriveTree';

type EditDriveField = 'account_id' | 'drive_name' | 'openlist_host';

export function EditDriveModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    pools,
    onRefreshAll,
    scheduleJobPoll,
    notify,
    editDrive: liveEditDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
  } = ctrl;

  const formId = useId();
  const formRef = useRef<HTMLFormElement | null>(null);
  const {
    errors: fieldErrors,
    setErrors,
    validate,
    clearAll,
  } = useFieldErrors<EditDriveField>(formRef);
  const savingRef = useRef(false);
  const isMountedRef = useRef(true);
  const lastEditDriveRef = useRef(liveEditDrive);
  if (liveEditDrive) {
    lastEditDriveRef.current = liveEditDrive;
  }
  const editDrive = liveEditDrive ?? lastEditDriveRef.current;

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  const activeDriveId = liveEditDrive?.original.drive_id ?? null;
  useEffect(() => {
    clearAll();
  }, [activeDriveId, clearAll]);

  if (!editDrive) return null;

  const isDirty = isEditDriveDirty(liveEditDrive);

  const updateDraft = (next: EditDriveDraft) => {
    if (!liveEditDrive) return;
    const nextErrors = reconcileEditDriveFieldErrors(fieldErrors, liveEditDrive, next);
    if (nextErrors !== fieldErrors) {
      setErrors(nextErrors);
    }
    setEditDrive(next);
  };

  const handleSave = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!liveEditDrive || savingRef.current) return;
    if (!validate(validateEditDriveDraft(editDrive))) {
      return;
    }
    savingRef.current = true;
    setSavingEdit(true);
    try {
      const res = await drivesApi.updateDrive(
        editDrive.original.drive_id,
        buildUpdateDrivePayload(editDrive)
      );
      if (isMountedRef.current) {
        setEditDrive(null);
      }
      notify(res.notice ? 'info' : 'success', res.notice || '已保存网盘配置');
      await onRefreshAll();
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      savingRef.current = false;
      if (isMountedRef.current) {
        setSavingEdit(false);
      }
    }
  };

  const runCalibrationPull = async (mode: 'continue' | 'recalibrate') => {
    if (!liveEditDrive || savingRef.current) return;
    if (!validate(validateEditDriveDraft(editDrive))) {
      return;
    }
    savingRef.current = true;
    setSavingEdit(true);
    try {
      const payload = buildUpdateDrivePayload(editDrive, {
        pull_concurrency_mode: 'auto',
        pull_concurrency: mode === 'recalibrate' ? 0 : editDrive.pull_concurrency || 0,
      });
      await drivesApi.updateDrive(editDrive.original.drive_id, payload);
      const res = await drivesApi.pullTree(
        editDrive.original.drive_id,
        mode === 'recalibrate' ? { recalibrate: true } : { continueCalibrate: true }
      );
      if (isMountedRef.current) {
        setEditDrive(null);
      }
      notify('info', res?.message || '已启动校准拉取');
      await onRefreshAll();
      if (isMountedRef.current) {
        scheduleJobPoll(200);
      }
    } catch (err: unknown) {
      notify('error', getErrorMessage(err));
    } finally {
      savingRef.current = false;
      if (isMountedRef.current) {
        setSavingEdit(false);
      }
    }
  };

  const isOpenList = editDrive.provider_type === 'open_list';
  const canSave = isOpenList
    ? Boolean(editDrive.drive_name.trim() && editDrive.openlist_config.host.trim())
    : Boolean(editDrive.drive_name.trim() && editDrive.account_id);

  return (
    <Modal
      open={Boolean(liveEditDrive)}
      title={`编辑网盘 - ${editDrive.original.drive_name}`}
      widthCls="max-w-lg"
      dirty={isDirty}
      busy={savingEdit}
      onClose={() => !savingEdit && setEditDrive(null)}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={savingEdit}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="submit"
            form={formId}
            disabled={savingEdit || !canSave}
            aria-busy={savingEdit || undefined}
            className={btnPrimaryCls}
          >
            {savingEdit ? '保存中...' : '保存修改'}
          </button>
        </>
      )}
    >
      <form id={formId} ref={formRef} noValidate onSubmit={(e) => void handleSave(e)}>
        {isOpenList ? (
          <OpenListConfigFields
            config={editDrive.openlist_config}
            driveIdForTest={editDrive.original.drive_id}
            hostError={fieldErrors.openlist_host}
            isEdit
            onChange={(nextCfg) => updateDraft({ ...editDrive, openlist_config: nextCfg })}
          />
        ) : (
          <>
            <EditDriveAccountFields
              editDrive={editDrive}
              accounts={accounts}
              pools={pools}
              accountError={fieldErrors.account_id}
              onChange={updateDraft}
            />
            <EditDriveStreamPolicySection
              editDrive={editDrive}
              accounts={accounts}
              pools={pools}
              busy={savingEdit}
              onChange={updateDraft}
              onContinueCalibrate={() => runCalibrationPull('continue')}
              onRecalibrate={() => runCalibrationPull('recalibrate')}
            />
          </>
        )}
        <EditDriveIdentityFields
          editDrive={editDrive}
          driveNameError={fieldErrors.drive_name}
          onChange={updateDraft}
        />
      </form>
    </Modal>
  );
}
