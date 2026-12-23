import type { WorkflowDefinition } from '../../../types/workflows';

function canonicalizeValue(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(canonicalizeValue);
  }
  if (value !== null && typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => a.localeCompare(b));
    return Object.fromEntries(entries.map(([k, v]) => [k, canonicalizeValue(v)]));
  }
  return value;
}

export function serializeWorkflowSnapshot(draft: WorkflowDefinition | null): string | null {
  return draft ? JSON.stringify(canonicalizeValue(draft)) : null;
}
