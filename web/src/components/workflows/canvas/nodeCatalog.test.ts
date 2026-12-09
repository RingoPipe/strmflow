import { describe, expect, it } from 'vitest';
import { NODE_H, NODE_W, WORKFLOW_NODE_CATALOG, getNodeMeta, isTriggerNode } from './nodeCatalog';

describe('nodeCatalog', () => {
  it('defines positive node dimensions and a complete catalog with unique kinds and valid categories', () => {
    expect(NODE_W).toBeGreaterThan(0);
    expect(NODE_H).toBeGreaterThan(0);
    expect(WORKFLOW_NODE_CATALOG.length).toBeGreaterThanOrEqual(15);

    const kinds = new Set<string>();
    const categories = new Set<string>();
    for (const meta of WORKFLOW_NODE_CATALOG) {
      expect(kinds.has(meta.kind)).toBe(false);
      kinds.add(meta.kind);
      categories.add(meta.category);
      expect(meta.label.trim().length).toBeGreaterThan(0);
      expect(meta.categoryLabel.trim().length).toBeGreaterThan(0);
      expect(meta.accent).toBeTruthy();
      expect(meta.badgeCls).toBeTruthy();
      expect(meta.icon).toBeDefined();
      expect(typeof meta.defaultConfig).toBe('object');
      expect(meta.defaultConfig).not.toBeNull();
    }

    expect(categories).toEqual(new Set(['trigger', 'control', 'core', 'ext']));
  });

  it('returns matching metadata via getNodeMeta and falls back to the first catalog entry for unknown kinds', () => {
    for (const entry of WORKFLOW_NODE_CATALOG) {
      expect(getNodeMeta(entry.kind)).toBe(entry);
    }
    expect(getNodeMeta('unknown_custom_kind')).toBe(WORKFLOW_NODE_CATALOG[0]);
    expect(getNodeMeta('')).toBe(WORKFLOW_NODE_CATALOG[0]);
  });

  it('classifies trigger_* kinds accurately via isTriggerNode', () => {
    for (const entry of WORKFLOW_NODE_CATALOG) {
      expect(isTriggerNode(entry.kind)).toBe(entry.category === 'trigger');
    }
    expect(isTriggerNode('trigger_custom')).toBe(true);
    expect(isTriggerNode('condition')).toBe(false);
    expect(isTriggerNode('task_sync')).toBe(false);
  });
});
