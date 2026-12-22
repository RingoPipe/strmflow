import { useId } from 'react';
import { Trash2 } from 'lucide-react';
import type {
  AppConfig,
  DriveRecord,
  SyncTask,
  WorkflowDefinition,
  WorkflowNode,
  WorkflowRunRecord,
} from '../../types';
import { FieldSelect, FormField } from '../ui/FormControls';
import { TabPanel } from '../ui/UnderlineTabs';
import { btnDangerCls, selectCls } from '../ui/styles';
import { isTriggerNode } from './canvas/nodeCatalog';
import { InspectorHeader } from './inspector/InspectorHeader';
import { NodeConnectionsSection } from './inspector/NodeConnectionsSection';
import { NodePositionSection } from './inspector/NodePositionSection';
import { WorkflowOverviewSection } from './inspector/WorkflowOverviewSection';
import { NodeKindConfigEditor } from './NodeKindConfigEditor';
import type { CommitHistoryOptions } from './useWorkflowHistory';
import { WorkflowRunsPanel } from './WorkflowRunsPanel';

export function WorkflowInspector({
  draft,
  selectedNode,
  rightMode,
  runs,
  loadingRuns = false,
  activeRun,
  config,
  drives,
  tasks,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onSetRightMode,
  onRefreshRuns,
  onSelectRun,
  onSelectNode,
  onDescriptionChange,
  onCopyWebhook,
  onRotateWebhookToken,
  onUpdateSelectedNode,
  onUpdateSelectedNodeConfig,
  onConnectNodes,
  onDeleteNode,
  onDeleteEdge,
}: {
  draft: WorkflowDefinition;
  selectedNode: WorkflowNode | null;
  rightMode: 'inspector' | 'runs';
  runs: WorkflowRunRecord[];
  loadingRuns?: boolean;
  activeRun: WorkflowRunRecord | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onSetRightMode: (mode: 'inspector' | 'runs') => void;
  onRefreshRuns: () => void;
  onSelectRun: (runId: string) => void;
  onSelectNode: (nodeId: string) => void;
  onDescriptionChange: (description: string) => void;
  onCopyWebhook: (message: string) => void;
  onRotateWebhookToken: () => void;
  onUpdateSelectedNode: (
    patch: Partial<WorkflowNode>,
    options?: boolean | CommitHistoryOptions
  ) => void;
  onUpdateSelectedNodeConfig: (patch: Record<string, unknown>) => void;
  onConnectNodes: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
}) {
  const tabsPrefix = useId();

  return (
    <div className="w-full xl:w-80 flex-1 xl:shrink-0 xl:min-h-0 border-t xl:border-t-0 xl:border-l border-border-subtle bg-surface-sidebar flex flex-col xl:overflow-hidden">
      <InspectorHeader
        rightMode={rightMode}
        runCount={runs.length}
        loadingRuns={loadingRuns}
        idPrefix={tabsPrefix}
        onSetRightMode={onSetRightMode}
        onRefreshRuns={onRefreshRuns}
      />

      <TabPanel
        id={`${tabsPrefix}-panel-${rightMode}`}
        labelledBy={`${tabsPrefix}-tab-${rightMode}`}
        className="flex-1 xl:overflow-y-auto p-3.5 space-y-3 text-xs"
      >
        {rightMode === 'runs' ? (
          <WorkflowRunsPanel
            runs={runs}
            loading={loadingRuns}
            activeRun={activeRun}
            onSelectRun={onSelectRun}
            onSelectNode={onSelectNode}
          />
        ) : !selectedNode ? (
          <WorkflowOverviewSection
            description={draft.description}
            webhookUrl={webhookUrl}
            visibleWebhookToken={visibleWebhookToken}
            rotatingToken={rotatingToken}
            onDescriptionChange={onDescriptionChange}
            onCopyWebhook={onCopyWebhook}
            onRotateWebhookToken={onRotateWebhookToken}
          />
        ) : (
          <div className="space-y-3">
            <NodePositionSection
              selectedNode={selectedNode}
              onUpdateSelectedNode={onUpdateSelectedNode}
            />

            <NodeConnectionsSection
              draft={draft}
              selectedNode={selectedNode}
              onConnectNodes={onConnectNodes}
              onDeleteEdge={onDeleteEdge}
            />

            <NodeKindConfigEditor
              selectedNode={selectedNode}
              config={config}
              drives={drives}
              tasks={tasks}
              webhookUrl={webhookUrl}
              visibleWebhookToken={visibleWebhookToken}
              rotatingToken={rotatingToken}
              onUpdateConfig={onUpdateSelectedNodeConfig}
              onCopyWebhook={() => onCopyWebhook('已复制触发地址')}
              onRotateWebhookToken={onRotateWebhookToken}
            />

            {!isTriggerNode(selectedNode.kind) && (
              <FormField
                label="节点出错时策略"
                className="pt-2 border-t border-border-default"
                labelClassName="block text-[11px] font-medium text-ink-muted mb-1"
              >
                <FieldSelect
                  value={selectedNode.on_error || 'stop'}
                  onChange={(e) =>
                    onUpdateSelectedNode({ on_error: e.target.value as 'stop' | 'continue' }, true)
                  }
                  className={selectCls}
                >
                  <option value="stop">中止下游分支（默认）</option>
                  <option value="continue">记录错误并继续执行下游</option>
                </FieldSelect>
              </FormField>
            )}

            <div className="pt-3 border-t border-border-default">
              <button
                type="button"
                onClick={() => onDeleteNode(selectedNode.id)}
                className={`${btnDangerCls} w-full`}
              >
                <Trash2 className="h-3.5 w-3.5" />
                删除节点
              </button>
            </div>
          </div>
        )}
      </TabPanel>
    </div>
  );
}
