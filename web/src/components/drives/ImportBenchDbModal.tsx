import React, { useEffect, useId, useRef, useState } from 'react';
import { drivesApi } from '../../api/drives';
import { useFieldErrors } from '../../hooks/useFieldErrors';
import { FieldInput, FieldSelect, FormRow } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { toSafeNonNegativeInt } from './driveHelpers';
import { createDefaultImportForm, type DriveTreeController } from './useDriveTree';
import { getErrorMessage } from '../../utils/error';

type ImportBenchDbField = 'sqlite_path' | 'account_id';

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

  const formId = useId();
  const formRef = useRef<HTMLFormElement | null>(null);
  const {
    errors: fieldErrors,
    validate,
    clearError,
    clearAll,
  } = useFieldErrors<ImportBenchDbField>(formRef);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const importingRef = useRef(false);
  const isMountedRef = useRef(true);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  const defaultAccountId = accounts[0]?.id || '';
  const isDirty =
    showImportModal &&
    (importForm.sqlite_path !== '' || importForm.account_id !== defaultAccountId);

  const closeAndReset = () => {
    clearAll();
    setSubmitError(null);
    if (closeImportBenchDbModal) {
      closeImportBenchDbModal();
    } else {
      setShowImportModal(false);
      setImportForm(createDefaultImportForm(defaultAccountId));
    }
  };

  const handleImport = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (importingRef.current) return;
    setSubmitError(null);
    const trimmedPath = importForm.sqlite_path.trim();
    const trimmedAccountId = importForm.account_id.trim();
    const valid = validate({
      sqlite_path: !trimmedPath
        ? '请填写 SQLite 文件路径'
        : trimmedPath.includes('\0')
          ? 'SQLite 文件路径包含非法字符'
          : undefined,
      account_id: !trimmedAccountId ? '请选择绑定账号' : undefined,
    });
    if (!valid) return;

    importingRef.current = true;
    setImporting(true);
    try {
      const res = await drivesApi.importBenchDb(trimmedPath, trimmedAccountId);
      if (isMountedRef.current) {
        closeAndReset();
      }
      const drivesImported = toSafeNonNegativeInt(res?.drives_imported);
      const nodesImported = toSafeNonNegativeInt(res?.nodes_imported);
      notify('success', `导入 ${drivesImported} 个盘，${nodesImported} 节点`);
      await onRefreshAll();
    } catch (err: unknown) {
      if (isMountedRef.current) {
        setSubmitError(getErrorMessage(err));
      }
    } finally {
      importingRef.current = false;
      if (isMountedRef.current) {
        setImporting(false);
      }
    }
  };

  return (
    <Modal
      open={showImportModal}
      title="导入外部 SQLite 目录树快照"
      widthCls="max-w-lg"
      dirty={isDirty}
      busy={importing}
      error={submitError}
      onClose={() => !importing && closeAndReset()}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={importing}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="submit"
            form={formId}
            disabled={importing}
            aria-busy={importing || undefined}
            className={btnPrimaryCls}
          >
            {importing ? '导入中...' : '开始导入'}
          </button>
        </>
      )}
    >
      <form id={formId} ref={formRef} noValidate onSubmit={(e) => void handleImport(e)}>
        <FormRow label="SQLite 路径" required error={fieldErrors.sqlite_path}>
          <FieldInput
            value={importForm.sqlite_path}
            onChange={(e) => {
              clearError('sqlite_path');
              setSubmitError(null);
              setImportForm({ ...importForm, sqlite_path: e.target.value });
            }}
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="绑定账号" required error={fieldErrors.account_id}>
          <FieldSelect
            value={importForm.account_id}
            onChange={(e) => {
              clearError('account_id');
              setSubmitError(null);
              setImportForm({ ...importForm, account_id: e.target.value });
            }}
            className={selectCls}
          >
            <option value="">请选择</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </FieldSelect>
        </FormRow>
      </form>
    </Modal>
  );
}
