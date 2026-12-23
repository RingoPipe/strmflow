import { FieldInput, FormField } from '../../../ui/FormControls';
import { inputCls } from '../../../ui/styles';
import type { BatchRenameRuleState, SetBatchRenameRuleField } from '../useBatchRename';

export function BatchRenameReplacePanel({
  ruleState,
  setRuleField,
}: {
  ruleState: BatchRenameRuleState;
  setRuleField: SetBatchRenameRuleField;
}) {
  return (
    <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 rounded-lg bg-surface-subtle/60 border border-border-subtle p-3.5">
      <FormField label="查找内容">
        <FieldInput
          value={ruleState.find}
          onChange={(e) => setRuleField('find', e.target.value)}
          placeholder={ruleState.useRegex ? '正则表达式，如 \\[.*?\\]' : '需要替换的文本'}
          className={inputCls}
        />
      </FormField>
      <FormField label="替换为">
        <FieldInput
          value={ruleState.replace}
          onChange={(e) => setRuleField('replace', e.target.value)}
          placeholder={ruleState.useRegex ? '支持 $1 $2 分组引用' : '留空表示删除'}
          className={inputCls}
        />
      </FormField>
      <div className="sm:col-span-2 flex flex-wrap items-center gap-5 pt-1">
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={ruleState.useRegex}
            onChange={(e) => setRuleField('useRegex', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          启用正则表达式
        </label>
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={ruleState.caseSensitive}
            onChange={(e) => setRuleField('caseSensitive', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          区分大小写
        </label>
        <label className="inline-flex items-center gap-2 text-xs text-slate-700 dark:text-zinc-300 cursor-pointer">
          <input
            type="checkbox"
            checked={ruleState.includeExt}
            onChange={(e) => setRuleField('includeExt', e.target.checked)}
            className="rounded border-control-border accent-emerald-600 dark:accent-emerald-400"
          />
          同时匹配扩展名
        </label>
      </div>
    </div>
  );
}
