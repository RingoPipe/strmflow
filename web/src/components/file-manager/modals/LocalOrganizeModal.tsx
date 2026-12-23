import { Modal } from '../../ui/Modal';
import { LocalOrganizeFooter } from './local-organize/LocalOrganizeFooter';
import { LocalOrganizeOptionsBar } from './local-organize/LocalOrganizeOptionsBar';
import { LocalOrganizeReportSection } from './local-organize/LocalOrganizeReportSection';
import { useLocalOrganizeModal } from './local-organize/useLocalOrganizeModal';

export function LocalOrganizeModal({
  open = true,
  rootPath,
  onClose,
  onDone,
}: {
  open?: boolean;
  rootPath: string;
  onClose: () => void;
  onDone: () => void;
}) {
  const {
    options,
    report,
    loading,
    executing,
    totalFound,
    canExecute,
    updateOption,
    runPreview,
    runExecute,
  } = useLocalOrganizeModal({ rootPath, onDone });

  return (
    <Modal
      open={open}
      title="本地目录整理（先预演 · 再清理）"
      widthCls="max-w-3xl"
      onClose={onClose}
      footer={
        <LocalOrganizeFooter
          rootPath={rootPath}
          loading={loading}
          executing={executing}
          totalFound={totalFound}
          canExecute={canExecute}
          onClose={onClose}
          onPreview={() => void runPreview()}
          onExecute={() => void runExecute()}
        />
      }
    >
      <div className="space-y-4">
        <LocalOrganizeOptionsBar
          options={options}
          executing={executing}
          onOptionChange={updateOption}
        />

        <LocalOrganizeReportSection loading={loading} report={report} />
      </div>
    </Modal>
  );
}
