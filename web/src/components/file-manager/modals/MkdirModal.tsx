import React, { useRef } from 'react';
import { Loader2 } from 'lucide-react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { FieldInput, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../../ui/styles';

interface MkdirModalProps {
  open?: boolean;
  name: string;
  busy: boolean;
  error?: React.ReactNode;
  onNameChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

export function MkdirModal({
  open = true,
  name,
  busy,
  error,
  onNameChange,
  onSubmit,
  onClose,
}: MkdirModalProps) {
  const formRef = useRef<HTMLFormElement | null>(null);
  const { errors: fieldErrors, validate, clearError, clearAll } = useFieldErrors<'name'>(formRef);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!validate({ name: !name.trim() ? '请输入文件夹名称' : undefined })) {
      return;
    }
    void onSubmit(e);
  };

  return (
    <Modal
      open={open}
      title="新建文件夹"
      widthCls="max-w-sm"
      dirty={name.trim().length > 0}
      busy={busy}
      error={error}
      onClose={() => {
        if (busy) return;
        clearAll();
        onClose();
      }}
      footer={({ requestClose }) => (
        <>
          <button type="button" onClick={requestClose} disabled={busy} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={(e) => handleSubmit(e)}
            className={btnPrimaryCls}
          >
            {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />}
            创建
          </button>
        </>
      )}
    >
      <form ref={formRef} noValidate onSubmit={handleSubmit}>
        <FormField
          label="文件夹名称"
          required
          error={fieldErrors.name}
          labelClassName="block text-xs font-medium text-ink-muted mb-1.5"
        >
          <FieldInput
            value={name}
            onChange={(e) => {
              clearError('name');
              onNameChange(e.target.value);
            }}
            autoFocus
            placeholder="输入名称"
            className={inputCls}
          />
        </FormField>
      </form>
    </Modal>
  );
}
