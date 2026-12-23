import { Modal } from '../../../ui/Modal';
import { btnSecondaryCls } from '../../../ui/styles';
import { CopySaEmailsBox } from '../../CopySaEmailsBox';
import { resolvePoolCopySaEmailsTitle } from './poolEditorHelpers';
import type { PoolCopySaEmailsModalProps } from './poolEditorTypes';

export function PoolCopySaEmailsModal({
  open = true,
  poolName,
  emails,
  onClose,
}: PoolCopySaEmailsModalProps) {
  return (
    <Modal
      open={open}
      title={resolvePoolCopySaEmailsTitle(poolName)}
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <CopySaEmailsBox emails={emails} />
    </Modal>
  );
}
