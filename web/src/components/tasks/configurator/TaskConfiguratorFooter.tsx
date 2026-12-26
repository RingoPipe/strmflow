import { btnPrimaryCls, btnSecondaryCls } from '../../ui/styles';

interface TaskConfiguratorFooterProps {
  saving: boolean;
  onRequestClose: () => void;
  onSave: () => void;
}

export function TaskConfiguratorFooter({
  saving,
  onRequestClose,
  onSave,
}: TaskConfiguratorFooterProps) {
  return (
    <>
      <button type="button" disabled={saving} onClick={onRequestClose} className={btnSecondaryCls}>
        取消
      </button>
      <button
        type="button"
        disabled={saving}
        aria-busy={saving || undefined}
        onClick={onSave}
        className={btnPrimaryCls}
      >
        {saving ? '保存中...' : '保存任务'}
      </button>
    </>
  );
}
