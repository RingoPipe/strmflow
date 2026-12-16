import { useRef, useState } from 'react';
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
import { createDefaultImportForm, type DriveTreeController } from './useDriveTree';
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
    closeImportBenchDbModal,
  } = ctrl;

  const [importing, setImporting] = useState(false);
  const importingRef = useRef(false);

  const defaultAccountId = accounts[0]?.id || '';
  const isDirty =
    showImportModal &&
    (importForm.sqlite_path !== '' || importForm.account_id !== defaultAccountId);

  const closeAndReset = () => {
    if (closeImportBenchDbModal) {
      closeImportBenchDbModal();
    } else {
      setShowImportModal(false);
      setImportForm(createDefaultImportForm(defaultAccountId));
    }
  };

  const handleImport = async () => {
    if (importingRef.current) return;
    importingRef.current = true;
    setImporting(true);
    try {
      const res = await drivesApi.importBenchDb(importForm.sqlite_path, importForm.account_id);
      closeAndReset();
      notify('success', `导入 ${res.drives_imported} 个盘，${res.nodes_imported} 节点`);
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      importingRef.current = false;
      setImporting(false);
    }
  };

  return (
    <Modal
      open={showImportModal}
      title="导入外部 SQLite 目录树快照"
      widthCls="max-w-lg"
      dirty={isDirty}
      busy={importing}
      onClose={() => !importing && closeAndReset()}
      footer={
        <button
          type="button"
          disabled={importing}
          onClick={() => void handleImport()}
          className={btnPrimaryCls}
        >
          {importing ? '导入中...' : '开始导入'}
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
