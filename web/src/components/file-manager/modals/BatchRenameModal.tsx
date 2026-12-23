import { useId } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import { Modal } from '../../ui/Modal';
import { TabPanel, UnderlineTabs } from '../../ui/UnderlineTabs';
import { RenameDiffPreview } from './RenameDiffPreview';
import { RenameTemplateBuilder } from './RenameTemplateBuilder';
import { BatchRenameAffixPanel } from './batch-rename/BatchRenameAffixPanel';
import { BatchRenameEpisodePanel } from './batch-rename/BatchRenameEpisodePanel';
import { BatchRenameFooter } from './batch-rename/BatchRenameFooter';
import { BatchRenameReplacePanel } from './batch-rename/BatchRenameReplacePanel';
import { BatchRenameSequencePanel } from './batch-rename/BatchRenameSequencePanel';
import { BATCH_RENAME_TABS } from './batch-rename/batchRenameTabs';
import { useBatchRename } from './useBatchRename';

export function BatchRenameModal({
  open = true,
  medium,
  driveId,
  items,
  onClose,
  onDone,
}: {
  open?: boolean;
  medium: string;
  driveId: string;
  items: FmEntry[];
  onClose: () => void;
  onDone: () => void;
}) {
  const {
    ruleState,
    rows,
    loading,
    previewErr,
    executing,
    isDirty,
    conflictCount,
    changedCount,
    setRuleField,
    handleExecute,
  } = useBatchRename({ medium, driveId, items, onClose, onDone });
  const tabsPrefix = useId();

  return (
    <Modal
      open={open}
      title={`批量重命名（已选 ${items.length} 项 · ${medium === 'gdrive' ? 'Google Drive' : '本地文件'}）`}
      widthCls="max-w-4xl"
      heightCls="sm:sf-modal-h-680"
      dirty={isDirty && !executing}
      subheader={
        <UnderlineTabs
          ariaLabel="批量重命名规则模式"
          idPrefix={tabsPrefix}
          active={ruleState.mode}
          onChange={(nextMode) => setRuleField('mode', nextMode)}
          tabs={BATCH_RENAME_TABS}
        />
      }
      onClose={onClose}
      footer={({ requestClose }) => (
        <BatchRenameFooter
          conflictCount={conflictCount}
          changedCount={changedCount}
          totalCount={rows.length}
          executing={executing}
          loading={loading}
          previewErr={previewErr}
          onClose={onClose}
          requestClose={requestClose}
          onExecute={() => void handleExecute()}
        />
      )}
    >
      <div className="space-y-4">
        <TabPanel
          id={`${tabsPrefix}-panel-${ruleState.mode}`}
          labelledBy={`${tabsPrefix}-tab-${ruleState.mode}`}
        >
          {ruleState.mode === 'template' && (
            <RenameTemplateBuilder
              tokens={ruleState.templateTokens}
              fieldOverrides={ruleState.fieldOverrides}
              epOffset={ruleState.epOffset}
              epPad={ruleState.epPad}
              onChangeTokens={(next) => setRuleField('templateTokens', next)}
              onChangeOverrides={(next) => setRuleField('fieldOverrides', next)}
              onChangeEpOffset={(next) => setRuleField('epOffset', next)}
              onChangeEpPad={(next) => setRuleField('epPad', next)}
            />
          )}

          {ruleState.mode === 'episode' && (
            <BatchRenameEpisodePanel ruleState={ruleState} setRuleField={setRuleField} />
          )}

          {ruleState.mode === 'replace' && (
            <BatchRenameReplacePanel ruleState={ruleState} setRuleField={setRuleField} />
          )}

          {ruleState.mode === 'affix' && (
            <BatchRenameAffixPanel ruleState={ruleState} setRuleField={setRuleField} />
          )}

          {ruleState.mode === 'sequence' && (
            <BatchRenameSequencePanel ruleState={ruleState} setRuleField={setRuleField} />
          )}
        </TabPanel>

        {previewErr && (
          <div
            role="alert"
            className="rounded-md border border-border-danger bg-surface-danger px-3 py-2 text-xs text-ink-danger"
          >
            {previewErr}
          </div>
        )}

        <RenameDiffPreview rows={rows} loading={loading} />
      </div>
    </Modal>
  );
}
