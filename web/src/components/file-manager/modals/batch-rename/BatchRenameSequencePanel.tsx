import { FieldInput, FormField } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import type { BatchRenameRuleState, SetBatchRenameRuleField } from '../useBatchRename';

export function BatchRenameSequencePanel({
  ruleState,
  setRuleField,
}: {
  ruleState: BatchRenameRuleState;
  setRuleField: SetBatchRenameRuleField;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-4 gap-3 rounded-lg bg-surface-subtle/60 border border-border-subtle p-3.5">
      <FormField label="名称前缀 ({title})">
        <FieldInput
          value={ruleState.title}
          onChange={(e) => setRuleField('title', e.target.value)}
          placeholder="留空保留原名"
          className={inputCls}
        />
      </FormField>
      <FormField label="起始序号">
        <FieldInput
          type="number"
          min={0}
          value={ruleState.startNum}
          onChange={(e) => setRuleField('startNum', Number(e.target.value))}
          className={inputCls}
        />
      </FormField>
      <div className="grid grid-cols-2 gap-2">
        <FormField label="步长">
          <FieldInput
            type="number"
            min={1}
            value={ruleState.step}
            onChange={(e) => setRuleField('step', Number(e.target.value))}
            className={inputCls}
          />
        </FormField>
        <FormField label="补零">
          <FieldInput
            type="number"
            min={1}
            max={5}
            value={ruleState.epPad}
            onChange={(e) => setRuleField('epPad', Number(e.target.value))}
            className={inputCls}
          />
        </FormField>
      </div>
      <FormField label="模板">
        <FieldInput
          value={ruleState.seqTpl}
          onChange={(e) => setRuleField('seqTpl', e.target.value)}
          className={inputCls}
        />
      </FormField>
    </div>
  );
}
