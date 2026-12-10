import React from 'react';
import { Loader2 } from 'lucide-react';
import {
  FieldInput,
  FormField,
  Modal,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
} from '../../UiPrimitives';

interface SingleRenameModalProps {
  open?: boolean;
  originalName: string;
  draft: string;
  busy: boolean;
  onDraftChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

export function SingleRenameModal({
  open = true,
  originalName,
  draft,
  busy,
  onDraftChange,
  onSubmit,
  onClose,
}: SingleRenameModalProps) {
  return (
    <Modal
      open={open}
      title="重命名"
      widthCls="max-w-md"
      onClose={() => !busy && onClose()}
      footer={
        <>
          <button type="button" onClick={onClose} disabled={busy} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={busy || !draft.trim() || draft.trim() === originalName}
            onClick={(e) => void onSubmit(e)}
            className={btnPrimaryCls}
          >
            {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            确定
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void onSubmit(e)}>
        <FormField
          label="新名称"
          labelClassName="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-2"
        >
          <FieldInput
            value={draft}
            onChange={(e) => onDraftChange(e.target.value)}
            autoFocus
            className={`${inputCls} font-mono`}
          />
        </FormField>
      </form>
    </Modal>
  );
}
