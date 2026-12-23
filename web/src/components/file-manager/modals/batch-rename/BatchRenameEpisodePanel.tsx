import { FieldInput, FormField } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import type { BatchRenameRuleState, SetBatchRenameRuleField } from '../useBatchRename';

export function BatchRenameEpisodePanel({
  ruleState,
  setRuleField,
}: {
  ruleState: BatchRenameRuleState;
  setRuleField: SetBatchRenameRuleField;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3 rounded-lg bg-surface-subtle/60 border border-border-subtle p-3.5">
      <FormField label="剧名（留空自动提取）" className="sm:col-span-2">
        <FieldInput
          value={ruleState.title}
          onChange={(e) => setRuleField('title', e.target.value)}
          placeholder="例如：葬送的芙莉莲"
          className={inputCls}
        />
      </FormField>
      <FormField label="季号 (S)">
        <FieldInput
          type="number"
          min={0}
          value={ruleState.season}
          onChange={(e) => setRuleField('season', e.target.value)}
          placeholder="自动"
          className={inputCls}
        />
      </FormField>
      <div className="grid grid-cols-2 gap-2">
        <FormField label="集数偏移">
          <FieldInput
            type="number"
            value={ruleState.epOffset}
            onChange={(e) => setRuleField('epOffset', Number(e.target.value))}
            className={inputCls}
          />
        </FormField>
        <FormField label="补零位数">
          <FieldInput
            type="number"
            min={1}
            max={4}
            value={ruleState.epPad}
            onChange={(e) => setRuleField('epPad', Number(e.target.value))}
            className={inputCls}
          />
        </FormField>
      </div>
      <FormField
        label="输出模板（支持 {title} {season} {ep} {tags} {ext}）"
        className="sm:col-span-3"
      >
        <FieldInput
          value={ruleState.episodeTpl}
          onChange={(e) => setRuleField('episodeTpl', e.target.value)}
          className={inputCls}
        />
      </FormField>
      <div className="flex items-end pb-1.5">
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={ruleState.keepTags}
            onChange={(e) => setRuleField('keepTags', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          保留尾部分辨率/字幕标签
        </label>
      </div>
    </div>
  );
}
