import { FieldInput, FormField } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import type { BatchRenameRuleState, SetBatchRenameRuleField } from '../useBatchRename';

export function BatchRenameAffixPanel({
  ruleState,
  setRuleField,
}: {
  ruleState: BatchRenameRuleState;
  setRuleField: SetBatchRenameRuleField;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-surface-subtle/60 border border-border-subtle p-3.5">
      <FormField label="添加前缀">
        <FieldInput
          value={ruleState.prefix}
          onChange={(e) => setRuleField('prefix', e.target.value)}
          className={inputCls}
        />
      </FormField>
      <FormField label="添加后缀（扩展名前）">
        <FieldInput
          value={ruleState.suffix}
          onChange={(e) => setRuleField('suffix', e.target.value)}
          className={inputCls}
        />
      </FormField>
      <FormField label="裁去开头字符数">
        <FieldInput
          type="number"
          min={0}
          value={ruleState.trimStart}
          onChange={(e) => setRuleField('trimStart', Number(e.target.value))}
          className={inputCls}
        />
      </FormField>
      <FormField label="裁去末尾字符数">
        <FieldInput
          type="number"
          min={0}
          value={ruleState.trimEnd}
          onChange={(e) => setRuleField('trimEnd', Number(e.target.value))}
          className={inputCls}
        />
      </FormField>
    </div>
  );
}
