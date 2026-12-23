import { CONTROL_NODES } from './controlNodes';
import { CORE_NODES } from './coreNodes';
import { INTEGRATION_NODES } from './integrationNodes';
import { TRIGGER_NODES } from './triggerNodes';
import type { NodeMeta } from './types';

export const WORKFLOW_NODE_CATALOG: NodeMeta[] = [
  ...TRIGGER_NODES,
  ...CONTROL_NODES,
  ...CORE_NODES,
  ...INTEGRATION_NODES,
];

export function getNodeMeta(kind: string): NodeMeta {
  return WORKFLOW_NODE_CATALOG.find((m) => m.kind === kind) || WORKFLOW_NODE_CATALOG[0];
}

export function isTriggerNode(kind: string): boolean {
  return kind.startsWith('trigger_');
}
