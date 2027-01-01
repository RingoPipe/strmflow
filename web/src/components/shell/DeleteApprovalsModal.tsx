import { memo } from 'react';
import { Modal } from '../ui/Modal';
import { DeleteApprovalsFooter } from './delete-approvals/DeleteApprovalsFooter';
import { DeleteCircuitBreakerBatchCard } from './delete-approvals/DeleteCircuitBreakerBatchCard';
import { MediaMigrationBatchCard } from './delete-approvals/MediaMigrationBatchCard';
import { OversizedMetaBatchCard } from './delete-approvals/OversizedMetaBatchCard';
import { useDeleteApprovalsActions } from './delete-approvals/useDeleteApprovalsActions';

interface DeleteApprovalsModalProps {
  open: boolean;
  onClose: () => void;
}

export const DeleteApprovalsModal = memo(function DeleteApprovalsModal({
  open,
  onClose,
}: DeleteApprovalsModalProps) {
  const {
    approvals,
    approvalBusyId,
    selectedByBatch,
    runningBatchIds,
    hasAnyRunningApproval,
    hasOversized,
    modalTitle,
    toggleItem,
    setBatchAll,
    rejectAllBatches,
    startApproveOversizedBatch,
    rejectOversizedBatch,
    approveDeleteBatch,
    rejectDeleteBatch,
  } = useDeleteApprovalsActions({ onClose });

  return (
    <Modal
      open={open}
      title={modalTitle}
      widthCls="max-w-3xl"
      onClose={() => !approvalBusyId && onClose()}
      footer={
        <DeleteApprovalsFooter
          hasOversized={hasOversized}
          canRejectAll={approvals.length > 1}
          isBusy={Boolean(approvalBusyId)}
          hasAnyRunningApproval={hasAnyRunningApproval}
          onRejectAll={rejectAllBatches}
          onClose={onClose}
        />
      }
    >
      {approvals.length === 0 ? (
        <div role="status" className="py-8 text-center text-xs text-ink-muted">
          暂无待处理的审批批次
        </div>
      ) : (
        <div className="space-y-3 sf-max-h-62vh overflow-y-auto">
          {approvals.map((batch) => {
            const batchRunning = runningBatchIds.has(batch.id);
            const batchLocked = Boolean(approvalBusyId) || batchRunning;
            const isBusy = approvalBusyId === batch.id;

            if (batch.kind === 'oversized_meta') {
              return (
                <OversizedMetaBatchCard
                  key={batch.id}
                  batch={batch}
                  selectedMap={selectedByBatch[batch.id] ?? {}}
                  isBusy={isBusy}
                  batchRunning={batchRunning}
                  batchLocked={batchLocked}
                  onToggleItem={toggleItem}
                  onSetBatchAll={setBatchAll}
                  onApproveSelected={startApproveOversizedBatch}
                  onRejectAll={(target) => rejectOversizedBatch(target)}
                  onMute={(target) => rejectOversizedBatch(target, { mute: true })}
                />
              );
            }

            if (batch.kind === 'media_migration') {
              return (
                <MediaMigrationBatchCard
                  key={batch.id}
                  batch={batch}
                  selectedMap={selectedByBatch[batch.id] ?? {}}
                  isBusy={isBusy}
                  batchRunning={batchRunning}
                  batchLocked={batchLocked}
                  onToggleItem={toggleItem}
                  onSetBatchAll={setBatchAll}
                  onApproveSelected={startApproveOversizedBatch}
                  onReject={rejectDeleteBatch}
                />
              );
            }

            return (
              <DeleteCircuitBreakerBatchCard
                key={batch.id}
                batch={batch}
                showKindBadge={hasOversized}
                isBusy={isBusy}
                batchRunning={batchRunning}
                batchLocked={batchLocked}
                onApprove={approveDeleteBatch}
                onReject={rejectDeleteBatch}
              />
            );
          })}
        </div>
      )}
    </Modal>
  );
});
