import { api } from '../../api';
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
import type { DriveTreeController } from './useDriveTree';

export function DriveAddImportModals({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    onRefreshAll,
    notify,
    showAddModal,
    setShowAddModal,
    showImportModal,
    setShowImportModal,
    newDrive,
    setNewDrive,
    importForm,
    setImportForm,
  } = ctrl;

  return (
    <>
      {showAddModal && (
        <Modal
          title="手动添加网盘"
          widthCls="max-w-lg"
          onClose={() => setShowAddModal(false)}
          footer={
            <>
              <button
                type="button"
                onClick={() => setShowAddModal(false)}
                className={btnSecondaryCls}
              >
                取消
              </button>
              <button
                type="button"
                onClick={async () => {
                  try {
                    await api.saveDrive(newDrive);
                    setShowAddModal(false);
                    notify('success', '已添加网盘');
                    await onRefreshAll();
                  } catch (e: any) {
                    notify('error', e.message);
                  }
                }}
                className={btnPrimaryCls}
              >
                确定
              </button>
            </>
          }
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
          <FormRow
            label="Webhook / 增量通知账号"
            tip="可选：单独指定用于 Google Push 监听、6 天自动续期与增量拉取的账号（强烈推荐选永不过期的 SA），留空默认跟随主账号"
          >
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
      )}

      {showImportModal && (
        <Modal
          title="导入外部 SQLite 目录树快照"
          widthCls="max-w-lg"
          onClose={() => setShowImportModal(false)}
          footer={
            <button
              type="button"
              onClick={async () => {
                try {
                  const res = await api.importBenchDb(
                    importForm.sqlite_path,
                    importForm.account_id
                  );
                  setShowImportModal(false);
                  notify('success', `导入 ${res.drives_imported} 个盘，${res.nodes_imported} 节点`);
                  await onRefreshAll();
                } catch (e: any) {
                  notify('error', e.message);
                }
              }}
              className={btnPrimaryCls}
            >
              开始导入
            </button>
          }
        >
          <FormRow label="SQLite 路径" required>
            <FieldInput
              value={importForm.sqlite_path}
              onChange={(e) => setImportForm({ ...importForm, sqlite_path: e.target.value })}
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="绑定账号" required>
            <FieldSelect
              value={importForm.account_id}
              onChange={(e) => setImportForm({ ...importForm, account_id: e.target.value })}
              className={selectCls}
            >
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}
                </option>
              ))}
            </FieldSelect>
          </FormRow>
        </Modal>
      )}
    </>
  );
}
