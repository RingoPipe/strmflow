import { useEffect, useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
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
  type EditDriveFieldErrors,
} from './edit-drive/editDriveForm';
import { EditDriveIdentityFields } from './edit-drive/EditDriveIdentityFields';
import { EditDriveStreamPolicySection } from './edit-drive/EditDriveStreamPolicySection';
import { OpenListConfigFields } from './OpenListConfigFields';
import type { DriveTreeController } from './useDriveTree';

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

  const [fieldErrors, setFieldErrors] = useState<EditDriveFieldErrors>({});
  const savingRef = useRef(false);
  const lastEditDriveRef = useRef(liveEditDrive);
  if (liveEditDrive) {
    lastEditDriveRef.current = liveEditDrive;
  }
  const editDrive = liveEditDrive ?? lastEditDriveRef.current;

  const activeDriveId = liveEditDrive?.original.drive_id ?? null;
  useEffect(() => {
    setFieldErrors({});
  }, [activeDriveId]);

  if (!editDrive) return null;

  const isDirty = isEditDriveDirty(liveEditDrive);

  const updateDraft = (next: EditDriveDraft) => {
    if (!liveEditDrive) return;
    setFieldErrors((curr) => reconcileEditDriveFieldErrors(curr, liveEditDrive, next));
    setEditDrive(next);
  };

  const handleSave = async () => {
    if (!liveEditDrive || savingRef.current) return;
    const nextErrors = validateEditDriveDraft(editDrive);
    if (Object.keys(nextErrors).length > 0) {
      setFieldErrors(nextErrors);
      return;
    }
    setFieldErrors({});
    savingRef.current = true;
    setSavingEdit(true);
    try {
      const res = await drivesApi.updateDrive(
        editDrive.original.drive_id,
        buildUpdateDrivePayload(editDrive)
      );
      setEditDrive(null);
      notify(res.notice ? 'info' : 'success', res.notice || '已保存网盘配置');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      savingRef.current = false;
      setSavingEdit(false);
    }
  };

  const runCalibrationPull = async (mode: 'continue' | 'recalibrate') => {
    if (!liveEditDrive) return;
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
      setEditDrive(null);
      notify('info', res.message);
      await onRefreshAll();
      scheduleJobPoll(200);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSavingEdit(false);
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
            type="button"
            disabled={savingEdit || !canSave}
            onClick={() => void handleSave()}
            className={btnPrimaryCls}
          >
            {savingEdit ? '保存中...' : '保存修改'}
          </button>
        </>
      )}
    >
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
    </Modal>
  );
}
