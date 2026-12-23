import { useState } from 'react';
import { Modal } from '../../ui/Modal';
import { PoolCopySaEmailsModal } from './pool-editor/PoolCopySaEmailsModal';
import { PoolEditorFieldsSection } from './pool-editor/PoolEditorFieldsSection';
import { PoolEditorFooter } from './pool-editor/PoolEditorFooter';
import { PoolMemberAccountsSection } from './pool-editor/PoolMemberAccountsSection';
import {
  canSavePool,
  resolvePoolEditorTitle,
  resolvePoolNameError,
} from './pool-editor/poolEditorHelpers';
import type { EditingPoolDraft, PoolEditorModalProps } from './pool-editor/poolEditorTypes';

export type { EditingPoolDraft };
export { PoolCopySaEmailsModal };

export function PoolEditorModal({
  open = true,
  editingPool,
  accounts,
  dirty = false,
  saving,
  fieldErrors = {},
  onChange,
  onToggleMember,
  onSave,
  onClose,
}: PoolEditorModalProps) {
  const [nameTouched, setNameTouched] = useState(false);
  const nameError = resolvePoolNameError(editingPool.name, nameTouched, fieldErrors.name);

  return (
    <Modal
      open={open}
      title={resolvePoolEditorTitle(editingPool)}
      widthCls="max-w-2xl"
      dirty={dirty}
      busy={saving}
      onClose={() => !saving && onClose()}
      footer={({ requestClose }) => (
        <PoolEditorFooter
          saving={saving}
          canSave={canSavePool(editingPool.name, saving)}
          onCancel={requestClose}
          onSave={onSave}
        />
      )}
    >
      <div className="space-y-2">
        <PoolEditorFieldsSection
          editingPool={editingPool}
          nameError={nameError}
          onNameTouched={() => setNameTouched(true)}
          onChange={onChange}
        />
        <PoolMemberAccountsSection
          accounts={accounts}
          selectedAccountIds={editingPool.account_ids}
          onToggleMember={onToggleMember}
        />
      </div>
    </Modal>
  );
}
