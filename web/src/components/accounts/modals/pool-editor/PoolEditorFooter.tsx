import { btnPrimaryCls, btnSecondaryCls } from '../../../ui/styles';

interface PoolEditorFooterProps {
  saving: boolean;
  canSave: boolean;
  onCancel: () => void;
  onSave: () => Promise<void>;
}

export function PoolEditorFooter({ saving, canSave, onCancel, onSave }: PoolEditorFooterProps) {
  return (
    <>
      <button type="button" disabled={saving} onClick={onCancel} className={btnSecondaryCls}>
        取消
      </button>
      <button
        type="button"
        disabled={!canSave}
        aria-busy={saving || undefined}
        onClick={() => void onSave()}
        className={btnPrimaryCls}
      >
        {saving ? '保存中...' : '保存号池'}
      </button>
    </>
  );
}
