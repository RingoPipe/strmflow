import { useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  Switch,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import { createDefaultNewDrive, type DriveTreeController } from './useDriveTree';
import { getErrorMessage } from '../../utils/error';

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
    if (closeAddDriveModal) {
      closeAddDriveModal();
    } else {
      setShowAddModal(false);
      setNewDrive(createDefaultNewDrive(defaultAccountId));
    }
  };

  const handleSubmit = async () => {
    if (submittingRef.current) return;
    submittingRef.current = true;
    setSubmitting(true);
    try {
      await drivesApi.saveDrive(newDrive);
      closeAndReset();
      notify('success', '已添加网盘');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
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
      <FormRow label="授权账号" required>
        <FieldSelect
          value={newDrive.account_id}
          onChange={(e) => setNewDrive({ ...newDrive, account_id: e.target.value })}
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
      <FormRow label="Drive ID" required tip="团队共享盘 ID 或个人盘填 root">
        <FieldInput
          value={newDrive.drive_id}
          onChange={(e) =>
            setNewDrive({
              ...newDrive,
              drive_id: e.target.value,
              is_team_drive: e.target.value.trim() !== 'root',
            })
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="显示名称" required>
        <FieldInput
          value={newDrive.drive_name}
          onChange={(e) => setNewDrive({ ...newDrive, drive_name: e.target.value })}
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
    </Modal>
  );
}
