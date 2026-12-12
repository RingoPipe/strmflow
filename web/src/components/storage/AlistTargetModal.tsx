import type { AlistTarget } from '../../types';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import {
  FieldInput,
  FormRow,
  Modal,
  SecretInput,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';
import { PathRulesEditor } from '../editors/RuleEditors';
import { getAlistTokenPlaceholder, getAlistTokenTip } from './storageHelpers';

interface AlistTargetModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<AlistTarget>;
  onChange: (next: ConfigArrayModalState<AlistTarget>) => void;
  onClose: () => void;
  onTest: (target: AlistTarget) => Promise<void>;
  onSave: () => Promise<boolean>;
}

export function AlistTargetModal({
  open = true,
  editing,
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
      onClose={onClose}
      footer={
        <>
          <button type="button" onClick={() => onTest(item)} className={btnSecondaryCls}>
            测试连接
          </button>
          <button type="button" onClick={onSave} className={btnPrimaryCls}>
            保存
          </button>
        </>
      }
    >
      <FormRow label="名称" required>
        <FieldInput
          value={item.name}
          onChange={(e) => updateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="Alist 地址" required>
        <FieldInput
          value={item.host}
          onChange={(e) => updateItem({ host: e.target.value })}
          placeholder="http://127.0.0.1:5244"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="管理 Token" required={!isEditing} tip={getAlistTokenTip(isEditing)}>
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
