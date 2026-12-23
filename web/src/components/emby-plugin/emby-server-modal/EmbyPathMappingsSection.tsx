import { useState } from 'react';
import type { EmbyServerConfig } from '../../../types/config';
import type { SyncTask } from '../../../types/tasks';
import { FormRow } from '../../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { PathRulesEditor } from '../../editors/RuleEditors';
import { buildTaskPathMapping } from '../embyPluginHelpers';

interface EmbyPathMappingsSectionProps {
  item: EmbyServerConfig;
  tasks: SyncTask[];
  onChangeItem: (next: EmbyServerConfig) => void;
}

export function EmbyPathMappingsSection({
  item,
  tasks,
  onChangeItem,
}: EmbyPathMappingsSectionProps) {
  const [helperTaskId, setHelperTaskId] = useState(tasks[0]?.id || '');
  const [helperEmbyDir, setHelperEmbyDir] = useState('/mnt/strm');

  const handleGeneratePathRule = () => {
    const mapping = buildTaskPathMapping(tasks, helperTaskId, helperEmbyDir);
    if (!mapping) return;
    onChangeItem({
      ...item,
      path_mappings: [...item.path_mappings, mapping],
    });
  };

  return (
    <FormRow label="路径映射" tip="将本地 STRM 前缀映射为 Emby 路径" group>
      <div className="space-y-2">
        <PathRulesEditor
          rules={item.path_mappings}
          onChange={(next) => onChangeItem({ ...item, path_mappings: next })}
          fromPlaceholder="本地 STRM 目录"
          toPlaceholder="Emby 容器目录"
        />
        {tasks.length > 0 && (
          <div className="grid grid-cols-1 sm:grid-cols-[minmax(0,1fr)_150px_auto] gap-1.5 items-center pt-1">
            <select
              aria-label="选择用于生成路径映射的同步任务"
              value={helperTaskId}
              onChange={(e) => setHelperTaskId(e.target.value)}
              className={`${selectCls} text-xs min-w-0`}
            >
              {tasks.map((t) => (
                <option key={t.id} value={t.id}>
                  按任务：{t.name} ({t.strm_output_dir})
                </option>
              ))}
            </select>
            <input
              aria-label="Emby 容器目标目录"
              value={helperEmbyDir}
              onChange={(e) => setHelperEmbyDir(e.target.value)}
              placeholder="Emby 目录"
              className={`${inputCls} font-mono text-xs min-w-0`}
            />
            <button
              type="button"
              onClick={handleGeneratePathRule}
              className={`${btnSecondaryCls} whitespace-nowrap`}
            >
              生成规则
            </button>
          </div>
        )}
      </div>
    </FormRow>
  );
}
