import type { WorkflowNode } from '../../../types/workflows';
import { FieldInput, FieldSelect, FormField } from '../../ui/FormControls';
import { inputCls, selectCls } from '../../ui/styles';
import {
  conditionRuleRequiresKeyword,
  conditionRuleRequiresThreshold,
  normalizeDelaySecondsInput,
  normalizeThresholdInput,
  resolveConditionRule,
} from './inspectorHelpers';

const INSPECTOR_LABEL_CLS = 'block text-[11px] font-medium text-ink-muted mb-1';

interface ControlConfigEditorProps {
  selectedNode: WorkflowNode;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
}

export function ControlConfigEditor({ selectedNode, onUpdateConfig }: ControlConfigEditorProps) {
  switch (selectedNode.kind) {
    case 'condition': {
      const rule = resolveConditionRule(selectedNode.config);
      return (
        <div className="space-y-2.5">
          <FormField
            label="分支条件规则（满足走绿 T，不满足走橙 F）"
            labelClassName={INSPECTOR_LABEL_CLS}
          >
            <FieldSelect
              value={rule}
              onChange={(e) => onUpdateConfig({ rule: e.target.value })}
              className={selectCls}
            >
              <option value="prev_has_changes">上游产生了新增或删除变更</option>
              <option value="prev_strm_created_gte">上游新建 STRM 数量 ≥ 阈值</option>
              <option value="prev_dedupe_found">上游检测到重名/空项 ≥ 阈值</option>
              <option value="prev_errors_empty">上游全部执行成功（无报错）</option>
              <option value="payload_contains">Webhook 入参包含关键词</option>
              <option value="always_true">恒为 True（调试）</option>
            </FieldSelect>
          </FormField>
          {conditionRuleRequiresThreshold(selectedNode.config.rule) && (
            <FormField label="数量阈值" labelClassName={INSPECTOR_LABEL_CLS}>
              <FieldInput
                type="number"
                min={1}
                value={selectedNode.config.threshold ?? 1}
                onChange={(e) =>
                  onUpdateConfig({ threshold: normalizeThresholdInput(e.target.value) })
                }
                className={inputCls}
              />
            </FormField>
          )}
          {conditionRuleRequiresKeyword(selectedNode.config.rule) && (
            <FormField label="匹配关键词" labelClassName={INSPECTOR_LABEL_CLS}>
              <FieldInput
                value={selectedNode.config.keyword || ''}
                onChange={(e) => onUpdateConfig({ keyword: e.target.value })}
                placeholder="例如 anime"
                className={inputCls}
              />
            </FormField>
          )}
        </div>
      );
    }

    case 'delay':
      return (
        <FormField label="等待秒数（0 ~ 3600）" labelClassName={INSPECTOR_LABEL_CLS}>
          <FieldInput
            type="number"
            min={0}
            max={3600}
            value={selectedNode.config.seconds ?? 5}
            onChange={(e) =>
              onUpdateConfig({ seconds: normalizeDelaySecondsInput(e.target.value) })
            }
            className={inputCls}
          />
        </FormField>
      );

    default:
      return null;
  }
}
