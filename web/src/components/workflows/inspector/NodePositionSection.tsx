import { ChevronDown, ChevronLeft, ChevronRight, ChevronUp } from 'lucide-react';
import type { WorkflowNode } from '../../../types/workflows';
import { FieldInput, FormField } from '../../ui/FormControls';
import { IconButton } from '../../ui/IconButton';
import { btnGhostCls, inputCls } from '../../ui/styles';
import { getNodeMeta } from '../canvas/nodeCatalog';
import type { CommitHistoryOptions } from '../useWorkflowHistory';
import { nudgeCoordinate, parseNodeCoordinate } from './inspectorHelpers';

interface NodePositionSectionProps {
  selectedNode: WorkflowNode;
  onUpdateSelectedNode: (
    patch: Partial<WorkflowNode>,
    options?: boolean | CommitHistoryOptions
  ) => void;
}

export function NodePositionSection({
  selectedNode,
  onUpdateSelectedNode,
}: NodePositionSectionProps) {
  const nodeMeta = getNodeMeta(selectedNode.kind);

  return (
    <>
      <div className="flex items-center justify-between">
        <span className={`rounded px-2 py-0.5 text-[11px] font-medium ${nodeMeta.badgeCls}`}>
          {nodeMeta.label}
        </span>
        <span className="font-mono text-[10px] text-ink-muted">{selectedNode.id}</span>
      </div>

      <FormField
        label="节点显示名称"
        labelClassName="block text-[11px] font-medium text-ink-muted mb-1"
      >
        <FieldInput
          value={selectedNode.label}
          onChange={(e) =>
            onUpdateSelectedNode(
              { label: e.target.value },
              { coalesceKey: `node:${selectedNode.id}:label` }
            )
          }
          className={inputCls}
        />
      </FormField>

      <div>
        <div className="block text-[11px] font-medium text-ink-muted mb-1">节点位置</div>
        <div className="flex items-center gap-1.5">
          <div className="flex items-center gap-1 flex-1 min-w-0">
            <span aria-hidden="true" className="text-[11px] font-medium text-ink-muted shrink-0">
              X
            </span>
            <input
              type="number"
              step={10}
              aria-label="X 坐标"
              value={selectedNode.x}
              onChange={(e) => {
                const val = parseNodeCoordinate(e.target.value);
                if (val !== null) {
                  onUpdateSelectedNode({ x: val }, true);
                }
              }}
              className={`${inputCls} lg:h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
            />
          </div>
          <div className="flex items-center gap-1 flex-1 min-w-0">
            <span aria-hidden="true" className="text-[11px] font-medium text-ink-muted shrink-0">
              Y
            </span>
            <input
              type="number"
              step={10}
              aria-label="Y 坐标"
              value={selectedNode.y}
              onChange={(e) => {
                const val = parseNodeCoordinate(e.target.value);
                if (val !== null) {
                  onUpdateSelectedNode({ y: val }, true);
                }
              }}
              className={`${inputCls} lg:h-8 !px-2 !text-xs font-mono [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none`}
            />
          </div>
          <div
            className="flex items-center gap-0.5 shrink-0"
            role="group"
            aria-label="微调节点位置"
          >
            <IconButton
              label="上移节点"
              onClick={(e) =>
                onUpdateSelectedNode({ y: nudgeCoordinate(selectedNode.y, -1, e.shiftKey) }, true)
              }
              className={`${btnGhostCls} lg:h-8 !px-1.5`}
            >
              <ChevronUp className="h-3.5 w-3.5" aria-hidden="true" />
            </IconButton>
            <IconButton
              label="下移节点"
              onClick={(e) =>
                onUpdateSelectedNode({ y: nudgeCoordinate(selectedNode.y, 1, e.shiftKey) }, true)
              }
              className={`${btnGhostCls} lg:h-8 !px-1.5`}
            >
              <ChevronDown className="h-3.5 w-3.5" aria-hidden="true" />
            </IconButton>
            <IconButton
              label="左移节点"
              onClick={(e) =>
                onUpdateSelectedNode({ x: nudgeCoordinate(selectedNode.x, -1, e.shiftKey) }, true)
              }
              className={`${btnGhostCls} lg:h-8 !px-1.5`}
            >
              <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
            </IconButton>
            <IconButton
              label="右移节点"
              onClick={(e) =>
                onUpdateSelectedNode({ x: nudgeCoordinate(selectedNode.x, 1, e.shiftKey) }, true)
              }
              className={`${btnGhostCls} lg:h-8 !px-1.5`}
            >
              <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
            </IconButton>
          </div>
        </div>
      </div>
    </>
  );
}
