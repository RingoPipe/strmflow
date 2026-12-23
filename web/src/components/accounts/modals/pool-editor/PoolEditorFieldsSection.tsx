import type { PoolScheduleStrategy } from '../../../../types/accounts';
import { FieldInput, FieldSelect, FormRow } from '../../../ui/FormControls';
import { inputCls, selectCls } from '../../../ui/styles';
import { POOL_STRATEGY_OPTIONS, parseCooldownBaseSecs } from './poolEditorHelpers';
import type { EditingPoolDraft } from './poolEditorTypes';

export interface PoolEditorFieldsSectionProps {
  editingPool: EditingPoolDraft;
  nameError?: string;
  onNameTouched: () => void;
  onChange: (next: EditingPoolDraft) => void;
}

export function PoolEditorFieldsSection({
  editingPool,
  nameError,
  onNameTouched,
  onChange,
}: PoolEditorFieldsSectionProps) {
  return (
    <>
      <FormRow label="号池名称" required error={nameError}>
        <FieldInput
          value={editingPool.name}
          onChange={(e) => {
            onNameTouched();
            onChange({ ...editingPool, name: e.target.value });
          }}
          placeholder="例如：动漫只读并发池"
          className={inputCls}
        />
      </FormRow>
      <FormRow label="备注说明">
        <FieldInput
          value={editingPool.description}
          onChange={(e) => onChange({ ...editingPool, description: e.target.value })}
          placeholder="选填，说明适用共享盘或项目来源"
          className={inputCls}
        />
      </FormRow>
      <FormRow
        label="API 调度策略"
        tip="选择号池内账号的请求分发方式"
        extra="最小并发优先避开繁忙账号；轮询均匀分发；主备仅在限流时切换。"
      >
        <FieldSelect
          value={editingPool.strategy}
          onChange={(e) =>
            onChange({
              ...editingPool,
              strategy: e.target.value as PoolScheduleStrategy,
            })
          }
          className={selectCls}
        >
          {POOL_STRATEGY_OPTIONS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow
        label="429 冷却基准（秒）"
        tip="触发 429 后的首次冷却秒数"
        extra="连续触发 429 限流时将指数退避拉长冷却时间。"
      >
        <FieldInput
          type="number"
          min={5}
          max={600}
          value={editingPool.cooldown_base_secs}
          onChange={(e) =>
            onChange({
              ...editingPool,
              cooldown_base_secs: parseCooldownBaseSecs(e.target.value),
            })
          }
          className={inputCls}
        />
      </FormRow>
    </>
  );
}
