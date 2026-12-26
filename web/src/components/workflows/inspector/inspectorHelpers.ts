import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import { isTriggerNode } from '../canvas/nodeCatalog';

interface CronPreset {
  label: string;
  val: string;
}

export const CRON_PRESETS: readonly CronPreset[] = [
  { label: '每晚 03:00', val: '0 3 * * *' },
  { label: '每 6 小时', val: '0 */6 * * *' },
  { label: '每周日 04:00', val: '0 4 * * 0' },
  { label: '每 30 分钟', val: '*/30 * * * *' },
];

export type ConnectionPort = 'out' | 'true' | 'false';

export function getDefaultConnectionPort(nodeKind: string | undefined): 'out' | 'true' {
  return nodeKind === 'condition' ? 'true' : 'out';
}

export function getOutgoingEdges(edges: WorkflowEdge[], nodeId: string): WorkflowEdge[] {
  return edges.filter((e) => e.source === nodeId);
}

export function getAvailableTargetNodes(
  nodes: WorkflowNode[],
  edges: WorkflowEdge[],
  selectedNode: WorkflowNode,
  port: ConnectionPort
): WorkflowNode[] {
  const activePort = selectedNode.kind === 'condition' ? port : 'out';
  return nodes.filter((n) => {
    if (n.id === selectedNode.id) return false;
    if (isTriggerNode(n.kind)) return false;
    const alreadyConnected = edges.some(
      (e) => e.source === selectedNode.id && e.source_port === activePort && e.target === n.id
    );
    return !alreadyConnected;
  });
}

export function parseNodeCoordinate(raw: string): number | null {
  const val = Number(raw);
  if (!Number.isFinite(val)) return null;
  return Math.round(val);
}

export function nudgeCoordinate(current: number, direction: -1 | 1, shiftKey: boolean): number {
  return current + direction * (shiftKey ? 50 : 10);
}

export function resolveConditionRule(config: Record<string, unknown>): string {
  return typeof config.rule === 'string' && config.rule ? config.rule : 'prev_has_changes';
}

export function conditionRuleRequiresThreshold(rule: string | undefined): boolean {
  return rule === 'prev_strm_created_gte' || rule === 'prev_dedupe_found';
}

export function conditionRuleRequiresKeyword(rule: string | undefined): boolean {
  return rule === 'payload_contains';
}

export function normalizeThresholdInput(raw: string): number {
  const val = Number(raw);
  if (!Number.isFinite(val) || val < 1) return 1;
  return Math.round(val);
}

export function normalizeDelaySecondsInput(raw: string): number {
  const val = Number(raw);
  if (!Number.isFinite(val) || val <= 0) return 0;
  return Math.min(3600, Math.round(val));
}

export function resolveTaskSyncMode(config: Record<string, unknown>): string {
  return typeof config.mode === 'string' && config.mode ? config.mode : 'full_tree';
}

export function resolveDedupeFlag(
  config: Record<string, unknown>,
  key: 'dry_run' | 'clean_zero_byte_files' | 'clean_empty_dirs'
): boolean {
  return config[key] !== false;
}
