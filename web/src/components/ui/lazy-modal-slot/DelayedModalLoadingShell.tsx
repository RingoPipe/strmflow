import { Modal } from '../Modal';
import { Skeleton } from '../Status';
import { btnSecondaryCls } from '../styles';
import { useDelayedVisibility } from './useDelayedVisibility';

interface DelayedModalLoadingShellProps {
  open: boolean;
  label: string;
  delayMs: number;
  onClose: () => void;
}

export function DelayedModalLoadingShell({
  open,
  label,
  delayMs,
  onClose,
}: DelayedModalLoadingShellProps) {
  const visible = useDelayedVisibility(open, delayMs);

  if (!visible) {
    return null;
  }

  return (
    <Modal
      open={open}
      title={`正在加载 ${label}`}
      widthCls="max-w-lg"
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          关闭
        </button>
      }
    >
      <div
        role="status"
        aria-busy="true"
        aria-label={`正在加载 ${label}`}
        className="space-y-3.5 py-1"
      >
        <Skeleton className="h-4 w-40" />
        <Skeleton className="h-10 w-full rounded-lg" />
        <Skeleton className="h-10 w-full rounded-lg" />
        <Skeleton className="h-10 w-3/4 rounded-lg" />
      </div>
    </Modal>
  );
}
