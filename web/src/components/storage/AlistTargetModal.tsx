import type { AlistTarget } from '../../types/config';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import { FieldInput, FormRow } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { SecretInput } from '../ui/SecretInput';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../ui/styles';
import { PathRulesEditor } from '../editors/RuleEditors';
import { getAlistTokenPlaceholder, getAlistTokenTip } from './storageHelpers';

interface AlistTargetModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<AlistTarget>;
  dirty?: boolean;
  saving?: boolean;
  testing?: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: ConfigArrayModalState<AlistTarget>) => void;
  onClose: () => void;
  onTest: (target: AlistTarget) => Promise<void>;
  onSave: () => Promise<boolean>;
}

export function AlistTargetModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  testing = false,
  fieldErrors = {},
  onChange,
  onClose,
  onTest,
  onSave,
}: AlistTargetModalProps) {
  const isEditing = editing.idx >= 0;
  const { item } = editing;
  const updateItem = (patch: Partial<AlistTarget>) => {
    onChange({ ...editing, item: { ...item, ...patch } });
  };

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑 Alist 实例' : '添加 Alist 实例'}
      widthCls="max-w-xl"
      dirty={dirty}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={saving}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving || testing}
            aria-busy={testing || undefined}
            onClick={() => void onTest(item)}
            className={btnSecondaryCls}
          >
            {testing ? '测试中...' : '测试连接'}
          </button>
          <button
            type="button"
            disabled={saving}
            aria-busy={saving || undefined}
            onClick={onSave}
            className={btnPrimaryCls}
          >
            {saving ? '保存中...' : '保存'}
          </button>
        </>
      )}
    >
      <FormRow label="名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => updateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="Alist 地址" required error={fieldErrors.host}>
        <FieldInput
          value={item.host}
          onChange={(e) => updateItem({ host: e.target.value })}
          placeholder="http://127.0.0.1:5244"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="管理 Token"
        required={!isEditing}
        error={fieldErrors.token}
        tip={getAlistTokenTip(isEditing)}
      >
        <SecretInput
          value={item.token}
          onChange={(v) => updateItem({ token: v })}
          placeholder={getAlistTokenPlaceholder(isEditing)}
        />
      </FormRow>
      <FormRow label="路径前缀映射" group>
        <PathRulesEditor
          rules={item.mappings}
          onChange={(next) => updateItem({ mappings: next })}
        />
      </FormRow>
    </Modal>
  );
}
