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

interface MkdirModalProps {
  open?: boolean;
  name: string;
  busy: boolean;
  onNameChange: (value: string) => void;
  onSubmit: (e: React.FormEvent) => Promise<void> | void;
  onClose: () => void;
}

export function MkdirModal({
  open = true,
  name,
  busy,
  onNameChange,
  onSubmit,
  onClose,
}: MkdirModalProps) {
  return (
    <Modal
      open={open}
      title="新建文件夹"
      widthCls="max-w-sm"
      onClose={() => !busy && onClose()}
      footer={
        <>
          <button type="button" onClick={onClose} disabled={busy} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={busy || !name.trim()}
            onClick={(e) => void onSubmit(e)}
            className={btnPrimaryCls}
          >
            {busy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
            创建
          </button>
        </>
      }
    >
      <form onSubmit={(e) => void onSubmit(e)}>
        <FormField
          label="文件夹名称"
          labelClassName="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1.5"
        >
          <FieldInput
            value={name}
            onChange={(e) => onNameChange(e.target.value)}
            autoFocus
            placeholder="输入名称"
            className={inputCls}
          />
        </FormField>
      </form>
    </Modal>
  );
}
