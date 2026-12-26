import { useEffect, useId, useState } from 'react';
import { mediaCatalogApi } from '../../../api/mediaCatalog';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import type { WorkflowNode } from '../../../types/workflows';
import { FieldSelect, FormField, Switch } from '../../ui/FormControls';
import { selectCls } from '../../ui/styles';

interface MediaMigrateConfigEditorProps {
  selectedNode: WorkflowNode;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
}

export function MediaMigrateConfigEditor({
  selectedNode,
  onUpdateConfig,
}: MediaMigrateConfigEditorProps) {
  const [rules, setRules] = useState<MediaMigrationRule[]>([]);
  const dryRunLabelId = useId();

  useEffect(() => {
    let active = true;
    void mediaCatalogApi
      .listRules()
      .then((list) => {
        if (active) setRules(list);
      })
      .catch(() => {
        if (active) setRules([]);
      });
    return () => {
      active = false;
    };
  }, []);

  const ruleId = String(selectedNode.config?.rule_id ?? '');
  const dryRun = Boolean(selectedNode.config?.dry_run);

  return (
    <div className="space-y-3">
      <FormField
        label="关联自动归档规则"
        labelClassName="block text-[11px] font-medium text-ink-muted mb-1"
      >
        <FieldSelect
          value={ruleId}
          onChange={(e) => onUpdateConfig({ rule_id: e.target.value })}
          className={selectCls}
        >
          <option value="">请选择自动归档规则...</option>
          {rules.map((r) => (
            <option key={r.id} value={r.id}>
              {r.name}
            </option>
          ))}
        </FieldSelect>
      </FormField>

      <div className="flex items-center justify-between gap-2 pt-1">
        <span id={dryRunLabelId} className="text-[11px] text-ink-secondary">
          仅模拟演练（Dry Run）
        </span>
        <Switch
          checked={dryRun}
          ariaLabelledBy={dryRunLabelId}
          onChange={(v) => onUpdateConfig({ dry_run: v })}
        />
      </div>
    </div>
  );
}
