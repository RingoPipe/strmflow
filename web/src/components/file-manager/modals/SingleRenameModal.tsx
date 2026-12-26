import React, { useRef } from 'react';
import { Loader2 } from 'lucide-react';
import { useFieldErrors } from '../../../hooks/useFieldErrors';
import { FieldInput, FormField } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../../ui/styles';

interface SingleRenameModalProps {
  open?: boolean;
  originalName: string;
  draft: string;
  busy: boolean;
  error?: React.ReactNode;
  onDraftChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

export function SingleRenameModal({
  open = true,
  originalName,
  draft,
  busy,
  error,
  onDraftChange,
  onSubmit,
  onClose,
}: SingleRenameModalProps) {
  const formRef = useRef<HTMLFormElement | null>(null);
  const { errors: fieldErrors, validate, clearError, clearAll } = useFieldErrors<'draft'>(formRef);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = draft.trim();
    const valid = validate({
      draft: !trimmed
        ? '请输入新名称'
        : trimmed === originalName
          ? '新名称不能与原名称相同'
          : undefined,
    });
    if (!valid) return;
    void onSubmit(e);
  };

  return (
    <Modal
      open={open}
      title="重命名"
      widthCls="max-w-md"
      dirty={draft !== originalName}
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
            确定
          </button>
        </>
      )}
    >
      <form ref={formRef} noValidate onSubmit={handleSubmit}>
        <FormField
          label="新名称"
          required
          error={fieldErrors.draft}
          labelClassName="block text-xs font-medium text-ink-muted mb-2"
        >
          <FieldInput
            value={draft}
            onChange={(e) => {
              clearError('draft');
              onDraftChange(e.target.value);
            }}
            autoFocus
            className={`${inputCls} font-mono`}
          />
        </FormField>
      </form>
    </Modal>
  );
}
