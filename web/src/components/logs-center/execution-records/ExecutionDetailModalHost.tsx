import { createRetryableLazy } from '../../shell/retryableLazy';
import { LazyModalPresence } from '../../ui/LazyModalPresence';
import { LazyModalSlot } from '../../ui/LazyModalSlot';
import type { ExecutionDetailItem } from '../logsCenterTypes';

const executionDetailModalLoader = createRetryableLazy(() =>
  import('../ExecutionDetailModal').then((m) => ({ default: m.ExecutionDetailModal }))
);

interface ExecutionDetailModalHostProps {
  detail: ExecutionDetailItem | null;
  onClose: () => void;
}

export function ExecutionDetailModalHost({ detail, onClose }: ExecutionDetailModalHostProps) {
  return (
    <LazyModalPresence data={detail}>
      {(activeDetail, open) => (
        <LazyModalSlot
          loader={executionDetailModalLoader}
          open={open}
          label="执行明细"
          contextDescription="当前执行记录筛选状态已保留"
          onClose={onClose}
          render={(ExecutionDetailModal) => (
            <ExecutionDetailModal open={open} detail={activeDetail} onClose={onClose} />
          )}
        />
      )}
    </LazyModalPresence>
  );
}
