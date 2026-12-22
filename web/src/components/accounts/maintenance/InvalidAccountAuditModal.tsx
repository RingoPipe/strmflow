import { Modal } from '../../ui/Modal';
import { ScrollableTable } from '../../ui/ScrollableTable';
import { SkeletonKpiCard, SkeletonTableRows } from '../../ui/Status';
import { tableThCls } from '../../ui/styles';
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
          <div className="space-y-3">
            <div className="text-ink-muted">
              正在并发实测每个账号的 Google 令牌签发状态（12 并发，通常 2–4 秒完成）...
            </div>
            <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
              {Array.from({ length: 5 }, (_, idx) => (
                <SkeletonKpiCard
                  key={idx}
                  label="正在加载巡检汇总..."
                  className="rounded-lg px-3 py-2 space-y-2"
                />
              ))}
            </div>
            <ScrollableTable
              label="账号凭证体检结果加载中"
              className="max-h-[44vh] overflow-y-auto rounded-lg border border-border-default"
            >
              <thead className="bg-surface-subtle">
                <tr>
                  <th scope="col" className={`${tableThCls} w-9`}>
                    选
                  </th>
                  <th scope="col" className={tableThCls}>
                    账号
                  </th>
                  <th scope="col" className={tableThCls}>
                    状态 / 延迟
                  </th>
                  <th scope="col" className={tableThCls}>
                    号池与网盘绑定
                  </th>
                  <th scope="col" className={tableThCls}>
                    检测详情
                  </th>
                </tr>
              </thead>
              <tbody className="sf-tbody">
                <SkeletonTableRows cols={5} rows={6} label="正在并发实测账号凭证..." />
              </tbody>
            </ScrollableTable>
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
