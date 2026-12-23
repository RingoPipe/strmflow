import type { SyncTask } from '../../../types/tasks';
import { Modal } from '../../ui/Modal';
import { btnSecondaryCls } from '../../ui/styles';
import { CompareStrmForm } from './compare-strm/CompareStrmForm';
import { CompareStrmResultsPanel } from './compare-strm/CompareStrmResultsPanel';
import { CompareStrmSummaryCards } from './compare-strm/CompareStrmSummaryCards';
import { useCompareStrmModal } from './compare-strm/useCompareStrmModal';

export function CompareStrmModal({
  open = true,
  driveId,
  folderId,
  cloudPath,
  tasks,
  onClose,
}: {
  open?: boolean;
  driveId: string;
  folderId: string;
  cloudPath: string;
  tasks: SyncTask[];
  onClose: () => void;
}) {
  const {
    formRef,
    fieldErrors,
    driveTasks,
    taskId,
    localDir,
    result,
    submitError,
    loading,
    fixing,
    tab,
    setTab,
    runCompare,
    handleTaskChange,
    handleLocalDirChange,
    handleGenerateMissing,
    handleDeleteOrphans,
  } = useCompareStrmModal({ driveId, folderId, tasks });

  return (
    <Modal
      open={open}
      title={`网盘 ↔ 本地 STRM 对照 · ${cloudPath}`}
      widthCls="max-w-4xl"
      heightCls="sm:sf-modal-h-660"
      error={submitError}
      onClose={onClose}
      footer={
        <button type="button" onClick={onClose} className={btnSecondaryCls}>
          {fixing ? '后台运行并关闭' : '关闭'}
        </button>
      }
    >
      <div className="space-y-4">
        <CompareStrmForm
          formRef={formRef}
          driveTasks={driveTasks}
          taskId={taskId}
          localDir={localDir}
          localDirError={fieldErrors.localDir}
          loading={loading}
          onTaskChange={handleTaskChange}
          onLocalDirChange={handleLocalDirChange}
          onSubmit={(e) => void runCompare(e)}
        />

        {result && (
          <>
            <CompareStrmSummaryCards
              matchedCount={result.matched_count}
              missingCount={result.missing_local.length}
              orphanCount={result.orphan_local.length}
            />

            <CompareStrmResultsPanel
              result={result}
              tab={tab}
              fixing={fixing}
              onTabChange={setTab}
              onGenerateMissing={() => void handleGenerateMissing()}
              onDeleteOrphans={() => void handleDeleteOrphans()}
            />
          </>
        )}
      </div>
    </Modal>
  );
}
