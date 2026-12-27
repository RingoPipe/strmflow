import type { RegexMappingRule } from '../../types/common';
import type { RcloneTarget } from '../../types/config';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { Modal } from '../ui/Modal';
import { SecretInput } from '../ui/SecretInput';
import {
  btnDangerToolbarCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
} from '../ui/styles';
import { PathRulesEditor, RegexRulesEditor } from '../editors/RuleEditors';
import {
  DEFAULT_RCLONE_ENDPOINT,
  RCLONE_ENDPOINTS,
  getRclonePasswordPlaceholder,
  getRclonePasswordTip,
  parseTimeoutSeconds,
} from './storageHelpers';

interface RcloneTargetModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<RcloneTarget>;
  dirty?: boolean;
  saving?: boolean;
  testing?: boolean;
  fieldErrors?: Record<string, string>;
  sharedRegexMappings: RegexMappingRule[];
  onChange: (next: ConfigArrayModalState<RcloneTarget>) => void;
  onClose: () => void;
  onTest: (target: RcloneTarget) => Promise<void>;
  onSave: () => Promise<boolean>;
}

export function RcloneTargetModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  testing = false,
  fieldErrors = {},
  sharedRegexMappings,
  onChange,
  onClose,
  onTest,
  onSave,
}: RcloneTargetModalProps) {
  const isEditing = editing.idx >= 0;
  const { item } = editing;
  const updateItem = (patch: Partial<RcloneTarget>) => {
    onChange({ ...editing, item: { ...item, ...patch } });
  };

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑 Rclone 实例' : '添加 Rclone 实例'}
      widthCls="max-w-2xl"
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
      <FormRow label="实例名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => updateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="RC 地址" required error={fieldErrors.host}>
        <FieldInput
          value={item.host}
          onChange={(e) => updateItem({ host: e.target.value })}
          placeholder="http://127.0.0.1:5572"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="刷新端点">
        <FieldSelect
          value={item.endpoint || DEFAULT_RCLONE_ENDPOINT}
          onChange={(e) => updateItem({ endpoint: e.target.value })}
          className={`${selectCls} font-mono text-xs`}
        >
          {RCLONE_ENDPOINTS.map((endpoint) => (
            <option key={endpoint} value={endpoint}>
              {endpoint}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow label="用户名">
        <FieldInput
          value={item.username}
          onChange={(e) => updateItem({ username: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="密码" tip={getRclonePasswordTip(isEditing)}>
        <div className="flex items-center gap-1.5">
          <div className="flex-1">
            <SecretInput
              value={item.password}
              onChange={(v) => updateItem({ password: v, clear_password: false })}
              placeholder={getRclonePasswordPlaceholder(isEditing, item.clear_password)}
            />
          </div>
          {isEditing && (
            <button
              type="button"
              aria-pressed={Boolean(item.clear_password)}
              onClick={() => updateItem({ password: '', clear_password: !item.clear_password })}
              className={`${
                item.clear_password ? btnDangerToolbarCls : btnSecondaryCls
              } whitespace-nowrap`}
            >
              {item.clear_password ? '取消清除' : '清除密码'}
            </button>
          )}
        </div>
      </FormRow>
      <FormRow label="超时时间 (秒)">
        <FieldInput
          type="number"
          min={1}
          value={item.timeout_seconds}
          onChange={(e) => updateItem({ timeout_seconds: parseTimeoutSeconds(e.target.value) })}
          className={`${inputCls} font-mono text-xs w-32`}
        />
      </FormRow>
      <FormRow label="阻塞等待完成" tip="等待 Rclone 刷新返回后再继续下一步">
        <Switch checked={item.wait_sync} onChange={(v) => updateItem({ wait_sync: v })} />
      </FormRow>
      <FormRow label="专属正则映射" group>
        <RegexRulesEditor
          rules={item.regex_mappings || []}
          sharedRules={sharedRegexMappings}
          onChange={(next) => updateItem({ regex_mappings: next })}
          showTester={false}
        />
      </FormRow>
      <FormRow label="前缀替换" group>
        <PathRulesEditor
          rules={item.mappings}
          onChange={(next) => updateItem({ mappings: next })}
        />
      </FormRow>
    </Modal>
  );
}
