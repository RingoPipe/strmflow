import { Loader2 } from 'lucide-react';
import { Modal } from '../../UiPrimitives';
import { AuditModalFooter } from './AuditModalFooter';
import { AuditResultsTable } from './AuditResultsTable';
import { AuditSummaryCards } from './AuditSummaryCards';
import { AuditToolbar } from './AuditToolbar';
import type { InvalidAccountAuditModalProps } from './auditHelpers';
import { useInvalidAccountAudit } from './useInvalidAccountAudit';

export function InvalidAccountAuditModal({
  open = true,
  poolId = '',
  poolName = '',
  onClose,
  onCleaned,
  notify,
}: InvalidAccountAuditModalProps) {
  const {
    loading,
    audit,
    filterMode,
    setFilterMode,
    selectedIds,
    selectedSet,
    cleanupMode,
    setCleanupMode,
    cleaning,
    cleanRes,
    filteredItems,
    hasDangling,
    canExecute,
    runAudit,
    selectAllDead,
    clearSelection,
    toggleAccountSelection,
    handleExecuteCleanup,
  } = useInvalidAccountAudit({ poolId, poolName, onCleaned, notify });

  return (
    <Modal
      open={open}
      title={poolId ? `无效账号巡检与清理 · 号池「${poolName}」` : '全部账号 · 无效账号巡检与清理'}
      widthCls="max-w-5xl"
      onClose={() => !cleaning && onClose()}
      footer={
        <AuditModalFooter
          audit={audit}
          selectedCount={selectedIds.length}
          hasDangling={hasDangling}
          loading={loading}
          cleaning={cleaning}
          canExecute={canExecute}
          cleanupMode={cleanupMode}
          onRerunAudit={() => void runAudit()}
          onClose={onClose}
          onExecuteCleanup={() => void handleExecuteCleanup()}
        />
      }
    >
      <div className="space-y-3 text-xs">
        {loading && !audit ? (
          <div className="flex flex-col items-center justify-center gap-2 py-12 text-ink-muted">
            <Loader2 className="h-6 w-6 animate-spin text-ink-success" />
            <div>正在并发实测每个账号的 Google 令牌签发状态（12 并发，通常 2–4 秒完成）...</div>
          </div>
        ) : audit ? (
          <>
            <AuditSummaryCards audit={audit} hasDangling={hasDangling} cleanRes={cleanRes} />
            <AuditToolbar
              audit={audit}
              poolId={poolId}
              filterMode={filterMode}
              cleanupMode={cleanupMode}
              onFilterModeChange={setFilterMode}
              onCleanupModeChange={setCleanupMode}
              onSelectAllDead={selectAllDead}
              onClearSelection={clearSelection}
            />
            <AuditResultsTable
              items={filteredItems}
              filterMode={filterMode}
              cleanupMode={cleanupMode}
              selectedSet={selectedSet}
              onToggleAccount={toggleAccountSelection}
            />
          </>
        ) : null}
      </div>
    </Modal>
  );
}
