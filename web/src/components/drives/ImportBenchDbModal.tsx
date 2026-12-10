import { drivesApi } from '../../api/drives';
import {
  FieldInput,
  FieldSelect,
  FormRow,
  Modal,
  btnPrimaryCls,
  inputCls,
  selectCls,
} from '../UiPrimitives';
import type { DriveTreeController } from './useDriveTree';
import { getErrorMessage } from '../../utils/error';

export function ImportBenchDbModal({ ctrl }: { ctrl: DriveTreeController }) {
  const {
    accounts,
    onRefreshAll,
    notify,
    showImportModal,
    setShowImportModal,
    importForm,
    setImportForm,
  } = ctrl;

  if (!showImportModal) return null;

  return (
    <Modal
      title="导入外部 SQLite 目录树快照"
      widthCls="max-w-lg"
      onClose={() => setShowImportModal(false)}
      footer={
        <button
          type="button"
          onClick={async () => {
            try {
              const res = await drivesApi.importBenchDb(
                importForm.sqlite_path,
                importForm.account_id
              );
              setShowImportModal(false);
              notify('success', `导入 ${res.drives_imported} 个盘，${res.nodes_imported} 节点`);
              await onRefreshAll();
            } catch (e: unknown) {
              notify('error', getErrorMessage(e));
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
  );
}
