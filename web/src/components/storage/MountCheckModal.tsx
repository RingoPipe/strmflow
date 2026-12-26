import type { CloudStatusRule } from '../../types/config';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import { FieldInput, FormRow } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../ui/styles';

interface MountCheckModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<CloudStatusRule>;
  dirty?: boolean;
  saving?: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: ConfigArrayModalState<CloudStatusRule>) => void;
  onClose: () => void;
  onSave: () => Promise<boolean>;
}

export function MountCheckModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  fieldErrors = {},
  onChange,
  onClose,
  onSave,
}: MountCheckModalProps) {
  const isEditing = editing.idx >= 0;
  const { item } = editing;
  const updateItem = (patch: Partial<CloudStatusRule>) => {
    onChange({ ...editing, item: { ...item, ...patch } });
  };

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑掉盘检测组' : '添加掉盘检测组'}
      widthCls="max-w-lg"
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
      <FormRow label="配置组名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => updateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow
        label="本地标志文件"
        tip="读取失败时判定掉盘并中止同步"
        extra="填写挂载盘内固定存在的文件路径。"
      >
        <FieldInput
          value={item.sign_file}
          onChange={(e) => updateItem({ sign_file: e.target.value })}
          placeholder="/mnt/rclone/gd/.mount_ok"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="远程探活 URL"
        error={fieldErrors.sign_file_url}
        tip="直链服务健康检查 HTTP 地址"
      >
        <FieldInput
          value={item.sign_file_url}
          onChange={(e) => updateItem({ sign_file_url: e.target.value })}
          placeholder="http://127.0.0.1:5244/api/public/settings"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
    </Modal>
  );
}
