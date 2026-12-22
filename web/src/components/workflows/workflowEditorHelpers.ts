import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition, WorkflowNode } from '../../types/workflows';
import { getNodeMeta, isTriggerNode } from './canvas/nodeCatalog';
import { uid } from './starterTemplates';

export function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return (
    tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || Boolean(target.isContentEditable)
  );
}

export function buildBlankWorkflowPayload(workflowCount: number): Partial<WorkflowDefinition> {
  const n1 = uid('n');
  return {
    name: `新工作流 ${workflowCount + 1}`,
    description: '',
    enabled: true,
    nodes: [
      {
        id: n1,
        kind: 'trigger_manual',
        label: '手动触发',
        x: 60,
        y: 120,
        config: {},
        on_error: 'stop',
      },
    ],
    edges: [],
  };
}

export function createNodeForDraft(
  draft: WorkflowDefinition,
  kind: string,
  drives: DriveRecord[],
  tasks: SyncTask[]
): WorkflowNode {
  const meta = getNodeMeta(kind);
  const maxX = draft.nodes.length > 0 ? Math.max(...draft.nodes.map((n) => n.x)) : -200;
  const avgY =
    draft.nodes.length > 0
      ? Math.round(draft.nodes.reduce((s, n) => s + n.y, 0) / draft.nodes.length)
      : 120;
  const newNode: WorkflowNode = {
    id: uid('n'),
    kind: meta.kind,
    label: meta.label,
    x: Math.max(40, maxX + 260),
    y: Math.max(40, avgY),
    config: structuredClone(meta.defaultConfig),
    on_error: 'stop',
  };
  if ('drive_id' in newNode.config && !newNode.config.drive_id && drives[0]) {
    newNode.config.drive_id = drives[0].drive_id;
  }
  if ('task_id' in newNode.config && !newNode.config.task_id && tasks[0]) {
    newNode.config.task_id = tasks[0].id;
  }
  return newNode;
}

export function appendNodeToDraft(
  prev: WorkflowDefinition,
  newNode: WorkflowNode,
  selectedNodeId: string | null
): WorkflowDefinition {
  const nextEdges = [...prev.edges];
  if (selectedNodeId && !newNode.kind.startsWith('trigger_')) {
    const src = prev.nodes.find((n) => n.id === selectedNodeId);
    if (src) {
      nextEdges.push({
        id: uid('e'),
        source: src.id,
        source_port: src.kind === 'condition' ? 'true' : 'out',
        target: newNode.id,
      });
    }
  }
  return {
    ...prev,
    nodes: [...prev.nodes, newNode],
    edges: nextEdges,
  };
}

export function connectNodesInDraft(
  prev: WorkflowDefinition,
  source: string,
  sourcePort: string,
  target: string
): WorkflowDefinition {
  if (!source || !target || source === target) return prev;
  const prevTarget = prev.nodes.find((n) => n.id === target);
  if (!prevTarget || isTriggerNode(prevTarget.kind)) return prev;
  const prevExists = prev.edges.some(
    (e) => e.source === source && e.source_port === sourcePort && e.target === target
  );
  if (prevExists) return prev;
  return {
    ...prev,
    edges: [...prev.edges, { id: uid('e'), source, source_port: sourcePort, target }],
  };
}

export function buildWebhookTriggerUrl(
  publicUrl: string,
  origin: string,
  workflowId: string,
  visibleToken: string
): string {
  const publicBase = (publicUrl || origin).replace(/\/+$/, '');
  return visibleToken
    ? `${publicBase}/api/workflows/${workflowId}/trigger?token=${encodeURIComponent(visibleToken)}`
    : `${publicBase}/api/workflows/${workflowId}/trigger?token=<已隐藏，点击重置获取新密钥>`;
}
