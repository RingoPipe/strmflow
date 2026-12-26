import React, { useRef, useState } from 'react';
import { FolderPlus, Loader2 } from 'lucide-react';
import { fileManagerApi } from '../../../api/filemanager';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { notify } from '../../../stores/toastStore';
import { FieldInput, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../../ui/styles';
import { getErrorMessage } from '../../../utils/error';

export function AddCustomRootModal({
  open = true,
  onClose,
  onAdded,
}: {
  open?: boolean;
  onClose: () => void;
  onAdded: () => void;
}) {
  const formRef = useRef<HTMLFormElement | null>(null);
  const { errors: fieldErrors, validate, clearError } = useFieldErrors<'path'>(formRef);
  const [name, setName] = useState('');
  const [path, setPath] = useState('/Media');
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const handleAdd = async (e: React.FormEvent) => {
    e.preventDefault();
    setSubmitError(null);
    if (!validate({ path: !path.trim() ? '请填写容器内绝对路径' : undefined })) {
      return;
    }
    setSaving(true);
    try {
      await fileManagerApi.fmAddRoot(name.trim(), path.trim());
      notify('success', `已添加本地目录「${name.trim() || path.trim()}」`);
      onAdded();
      onClose();
    } catch (err: unknown) {
      setSubmitError(getErrorMessage(err, '添加失败'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      title="添加本地常用目录"
      widthCls="max-w-md"
      dirty={name !== '' || path !== '/Media'}
      busy={saving}
      error={submitError}
      onClose={() => !saving && onClose()}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            onClick={requestClose}
            disabled={saving}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={(e) => void handleAdd(e)}
            className={btnPrimaryCls}
          >
            {saving ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            添加
          </button>
        </>
      )}
    >
      <form ref={formRef} noValidate onSubmit={(e) => void handleAdd(e)} className="space-y-3.5">
        <FormField label="显示名称（选填）">
          <FieldInput
            value={name}
            onChange={(e) => {
              setSubmitError(null);
              setName(e.target.value);
            }}
            placeholder="例如：下载目录 / 媒体库"
            className={inputCls}
          />
        </FormField>
        <FormField
          label="容器内绝对路径"
          required
          error={fieldErrors.path}
          extra="系统目录（如 `/`、`/etc`、`/usr`）仅可浏览，禁止删除或移动。"
        >
          <FieldInput
            value={path}
            onChange={(e) => {
              clearError('path');
              setSubmitError(null);
              setPath(e.target.value);
            }}
            placeholder="/Media 或 /data"
            className={`${inputCls} font-mono`}
          />
        </FormField>
      </form>
    </Modal>
  );
}
