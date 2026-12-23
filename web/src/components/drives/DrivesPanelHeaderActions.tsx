import { Plus, Upload } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';

interface DrivesPanelHeaderActionsProps {
  onOpenImportModal: () => void;
  onOpenAddModal: () => void;
}

export function DrivesPanelHeaderActions({
  onOpenImportModal,
  onOpenAddModal,
}: DrivesPanelHeaderActionsProps) {
  return (
    <>
      <button type="button" onClick={onOpenImportModal} className={btnSecondaryCls}>
        <Upload className="h-3.5 w-3.5" aria-hidden="true" /> 导入快照
      </button>
      <button type="button" onClick={onOpenAddModal} className={btnPrimaryCls}>
        <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加网盘
      </button>
    </>
  );
}
