import { describe, expect, it } from 'vitest';
import { makeDrive, makeTask } from '../../test/fixtures';
import type { WorkflowEdge, WorkflowNode } from '../../types/workflows';
import { WORKFLOW_NODE_CATALOG, isTriggerNode } from './canvas/nodeCatalog';
import { buildStarterTemplate, uid, type StarterTemplateKey } from './starterTemplates';

const ALL_TEMPLATE_KEYS: StarterTemplateKey[] = ['nightly_tree', 'webhook_dedupe', 'push_chain'];

const CATALOG_KINDS = new Set(WORKFLOW_NODE_CATALOG.map((m) => m.kind));

function isAcyclicDag(nodes: WorkflowNode[], edges: WorkflowEdge[]): boolean {
  const inDeg = new Map<string, number>();
  const adj = new Map<string, string[]>();
  for (const n of nodes) {
    inDeg.set(n.id, 0);
    adj.set(n.id, []);
  }
  for (const e of edges) {
    if (!inDeg.has(e.source) || !inDeg.has(e.target)) return false;
    if (e.source === e.target) return false;
    adj.get(e.source)!.push(e.target);
    inDeg.set(e.target, (inDeg.get(e.target) ?? 0) + 1);
  }

  const queue: string[] = [];
  for (const [id, deg] of inDeg.entries()) {
    if (deg === 0) queue.push(id);
  }
  let visited = 0;
  while (queue.length > 0) {
    const cur = queue.shift()!;
    visited++;
    for (const next of adj.get(cur) || []) {
      const nextDeg = (inDeg.get(next) ?? 0) - 1;
      inDeg.set(next, nextDeg);
      if (nextDeg === 0) queue.push(next);
    }
  }
  return visited === nodes.length;
}

describe('starterTemplates', () => {
  describe('uid', () => {
    it('generates prefixed non-empty identifiers that differ across calls', () => {
      const generated = new Set(Array.from({ length: 50 }, () => uid('node')));
      expect(generated.size).toBe(50);
      for (const id of generated) {
        expect(id).toMatch(/^node_[a-z0-9]+$/);
      }
    });
  });

  describe.each(ALL_TEMPLATE_KEYS)('buildStarterTemplate("%s")', (key) => {
    it('produces structurally valid DAG with unique IDs, known node kinds, and valid ports', () => {
      const drives = [makeDrive({ drive_id: 'drv-alpha' })];
      const tasks = [makeTask({ id: 'task-alpha' })];
      const tpl = buildStarterTemplate(key, drives, tasks);

      expect(tpl.name).toBeTruthy();
      expect(tpl.description).toBeTruthy();
      expect(typeof tpl.enabled).toBe('boolean');

      const nodes = tpl.nodes ?? [];
      const edges = tpl.edges ?? [];
      expect(nodes.length).toBeGreaterThanOrEqual(4);
      expect(edges.length).toBeGreaterThanOrEqual(3);

      // Unique node and edge IDs
      const nodeIds = new Set(nodes.map((n) => n.id));
      expect(nodeIds.size).toBe(nodes.length);
      const edgeIds = new Set(edges.map((e) => e.id));
      expect(edgeIds.size).toBe(edges.length);

      // Every node has valid catalog kind, label, coordinates, and on_error policy
      for (const node of nodes) {
        expect(CATALOG_KINDS.has(node.kind)).toBe(true);
        expect(node.label.trim().length).toBeGreaterThan(0);
        expect(Number.isFinite(node.x)).toBe(true);
        expect(Number.isFinite(node.y)).toBe(true);
        expect(['stop', 'continue']).toContain(node.on_error);
      }

      // Contains at least one trigger node and at least one non-trigger action node
      const triggers = nodes.filter((n) => isTriggerNode(n.kind));
      const nonTriggers = nodes.filter((n) => !isTriggerNode(n.kind));
      expect(triggers.length).toBeGreaterThanOrEqual(1);
      expect(nonTriggers.length).toBeGreaterThanOrEqual(1);

      // Every edge connects valid nodes, never targets a trigger, and uses valid source_port
      const nodeById = new Map(nodes.map((n) => [n.id, n]));
      for (const edge of edges) {
        const src = nodeById.get(edge.source);
        const dst = nodeById.get(edge.target);
        expect(src).toBeDefined();
        expect(dst).toBeDefined();
        expect(isTriggerNode(dst!.kind)).toBe(false);
        if (src!.kind === 'condition') {
          expect(['true', 'false']).toContain(edge.source_port);
        } else {
          expect(edge.source_port).toBe('out');
        }
      }

      // Acyclic DAG
      expect(isAcyclicDag(nodes, edges)).toBe(true);
    });

    it('generates fresh node and edge IDs on repeated invocations', () => {
      const first = buildStarterTemplate(key, [], []);
      const second = buildStarterTemplate(key, [], []);

      const firstIds = new Set([
        ...(first.nodes ?? []).map((n) => n.id),
        ...(first.edges ?? []).map((e) => e.id),
      ]);
      const secondIds = [
        ...(second.nodes ?? []).map((n) => n.id),
        ...(second.edges ?? []).map((e) => e.id),
      ];
      for (const id of secondIds) {
        expect(firstIds.has(id)).toBe(false);
      }
    });
  });

  it('binds first drive_id and task_id when provided and falls back to empty string when absent', () => {
    const drives = [
      makeDrive({ drive_id: 'drv-primary' }),
      makeDrive({ drive_id: 'drv-secondary' }),
    ];
    const tasks = [makeTask({ id: 'task-primary' }), makeTask({ id: 'task-secondary' })];

    const nightly = buildStarterTemplate('nightly_tree', drives, tasks);
    expect(nightly.nodes?.find((n) => n.kind === 'trigger_cron')?.config.cron).toBe('0 3 * * *');
    expect(nightly.nodes?.find((n) => n.kind === 'drive_pull_tree')?.config.drive_id).toBe(
      'drv-primary'
    );
    expect(nightly.nodes?.find((n) => n.kind === 'task_sync')?.config.task_id).toBe('task-primary');

    const dedupe = buildStarterTemplate('webhook_dedupe', drives, tasks);
    expect(dedupe.enabled).toBe(true);
    expect(dedupe.nodes?.find((n) => n.kind === 'drive_dedupe')?.config.drive_id).toBe(
      'drv-primary'
    );
    expect(dedupe.nodes?.find((n) => n.kind === 'drive_dedupe')?.config.dry_run).toBe(true);

    const push = buildStarterTemplate('push_chain', drives, tasks);
    expect(push.nodes?.find((n) => n.kind === 'trigger_event')?.config.drive_id).toBe(
      'drv-primary'
    );
    expect(push.nodes?.some((n) => n.kind === 'merge')).toBe(true);

    const emptyNightly = buildStarterTemplate('nightly_tree', [], []);
    expect(emptyNightly.nodes?.find((n) => n.kind === 'drive_pull_tree')?.config.drive_id).toBe('');
    expect(emptyNightly.nodes?.find((n) => n.kind === 'task_sync')?.config.task_id).toBe('');

    const emptyDedupe = buildStarterTemplate('webhook_dedupe', [], []);
    expect(emptyDedupe.nodes?.find((n) => n.kind === 'drive_dedupe')?.config.drive_id).toBe('');

    const emptyPush = buildStarterTemplate('push_chain', [], []);
    expect(emptyPush.nodes?.find((n) => n.kind === 'trigger_event')?.config.drive_id).toBe('');
  });

  it('never emits duplicate (source, source_port, target) edges in any starter template', () => {
    for (const key of ALL_TEMPLATE_KEYS) {
      const tpl = buildStarterTemplate(key, [], []);
      const edges = tpl.edges ?? [];
      const edgeKeys = new Set(edges.map((e) => `${e.source}:${e.source_port}->${e.target}`));
      expect(edgeKeys.size).toBe(edges.length);
    }
  });
});
