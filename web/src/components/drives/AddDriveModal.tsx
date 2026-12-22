import React, { useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { createDefaultNewDrive, type DriveTreeController } from './useDriveTree';
import { getErrorMessage } from '../../utils/error';

type AddDriveField = 'account_id' | 'drive_id' | 'drive_name';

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
  const isDirty =
    showAddModal &&
    (newDrive.drive_id !== '' ||
      newDrive.account_id !== defaultAccountId ||
      newDrive.watch_account_id !== '' ||
      newDrive.drive_name !== '' ||
      newDrive.remark !== '' ||
      newDrive.is_team_drive !== true);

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
    const valid = validate({
      account_id: !newDrive.account_id.trim() ? '请选择授权账号' : undefined,
      drive_id: !newDrive.drive_id.trim() ? '请填写 Drive ID' : undefined,
      drive_name: !newDrive.drive_name.trim() ? '请填写显示名称' : undefined,
    });
    if (!valid) return;

    submittingRef.current = true;
    setSubmitting(true);
    try {
      await drivesApi.saveDrive(newDrive);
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
        <FormRow label="授权账号" required error={fieldErrors.account_id}>
          <FieldSelect
            value={newDrive.account_id}
            onChange={(e) => {
              clearError('account_id');
              setSubmitError(null);
              setNewDrive({ ...newDrive, account_id: e.target.value });
            }}
            className={selectCls}
          >
            <option value="">请选择</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                {a.name}
              </option>
            ))}
          </FieldSelect>
        </FormRow>
        <FormRow label="Webhook / 增量通知账号" tip="可选，指定推送监听与增量拉取专用账号">
          <FieldSelect
            value={newDrive.watch_account_id}
            onChange={(e) => setNewDrive({ ...newDrive, watch_account_id: e.target.value })}
            className={selectCls}
          >
            <option value="">-- 跟随主账号（默认） --</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.auth_type === 'service_account' ? '[SA · 永不过期] ' : '[OAuth] '}
                {a.name}
              </option>
            ))}
          </FieldSelect>
        </FormRow>
        <FormRow
          label="Drive ID"
          required
          error={fieldErrors.drive_id}
          tip="团队共享盘 ID 或个人盘填 root"
        >
          <FieldInput
            value={newDrive.drive_id}
            onChange={(e) => {
              clearError('drive_id');
              setSubmitError(null);
              setNewDrive({
                ...newDrive,
                drive_id: e.target.value,
                is_team_drive: e.target.value.trim() !== 'root',
              });
            }}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="显示名称" required error={fieldErrors.drive_name}>
          <FieldInput
            value={newDrive.drive_name}
            onChange={(e) => {
              clearError('drive_name');
              setSubmitError(null);
              setNewDrive({ ...newDrive, drive_name: e.target.value });
            }}
            className={inputCls}
          />
        </FormRow>
        <FormRow label="备注">
          <FieldInput
            value={newDrive.remark}
            onChange={(e) => setNewDrive({ ...newDrive, remark: e.target.value })}
            className={inputCls}
          />
        </FormRow>
        <FormRow label="团队共享盘">
          <Switch
            checked={newDrive.is_team_drive}
            onChange={(v) => setNewDrive({ ...newDrive, is_team_drive: v })}
          />
        </FormRow>
      </form>
    </Modal>
  );
}
