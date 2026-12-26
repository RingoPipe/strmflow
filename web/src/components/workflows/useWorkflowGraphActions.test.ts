import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { makeDrive, makeTask, makeWorkflow } from '../../test/fixtures';
import type { WorkflowDefinition } from '../../types/workflows';
import { useWorkflowGraphActions } from './useWorkflowGraphActions';
import type { CommitHistoryOptions } from './useWorkflowHistory';

function createHarness(initialDraft: WorkflowDefinition | null = makeWorkflow()) {
  let currentDraft = initialDraft;
  const setSelectedNodeId = vi.fn();
  const setSelectedEdgeId = vi.fn();
  const setRightMode = vi.fn();
  const commitHistory = vi.fn(
    (
      updater: (prev: WorkflowDefinition) => WorkflowDefinition,
      _options?: CommitHistoryOptions
    ) => {
      if (currentDraft) {
        currentDraft = updater(currentDraft);
      }
    }
  );

  return {
    getDraft: () => currentDraft,
    setSelectedNodeId,
    setSelectedEdgeId,
    setRightMode,
    commitHistory,
  };
}

describe('useWorkflowGraphActions', () => {
  it('adds a node with default drive/task config, auto-connects from selected node, and focuses inspector', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 'cond-1',
          kind: 'condition',
          label: '判断',
          x: 100,
          y: 120,
          config: { rule: 'prev_has_changes' },
          on_error: 'stop',
        },
      ],
      edges: [],
    });
    const h = createHarness(draft);
    const drives = [makeDrive({ drive_id: 'drv-9' })];
    const tasks = [makeTask({ id: 'task-9' })];

    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives,
        tasks,
        selectedNodeId: 'cond-1',
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    act(() => {
      result.current.addNodeToDraft('task_sync');
    });

    expect(h.commitHistory).toHaveBeenCalledTimes(1);
    const updated = h.getDraft()!;
    expect(updated.nodes).toHaveLength(2);
    const added = updated.nodes[1];
    expect(added.kind).toBe('task_sync');
    expect(added.config.task_id).toBe('task-9');
    expect(updated.edges).toHaveLength(1);
    expect(updated.edges[0]).toMatchObject({
      source: 'cond-1',
      source_port: 'true',
      target: added.id,
    });
    expect(h.setSelectedNodeId).toHaveBeenCalledWith(added.id);
    expect(h.setRightMode).toHaveBeenCalledWith('inspector');
  });

  it('does not add nodes when draft is null and does not auto-connect trigger nodes', () => {
    const nullHarness = createHarness(null);
    const { result: nullResult } = renderHook(() =>
      useWorkflowGraphActions({
        draft: null,
        drives: [],
        tasks: [],
        selectedNodeId: null,
        selectedEdgeId: null,
        setSelectedNodeId: nullHarness.setSelectedNodeId,
        setSelectedEdgeId: nullHarness.setSelectedEdgeId,
        setRightMode: nullHarness.setRightMode,
        commitHistory: nullHarness.commitHistory,
      })
    );

    act(() => {
      nullResult.current.addNodeToDraft('notify_message');
    });
    expect(nullHarness.commitHistory).not.toHaveBeenCalled();

    const draft = makeWorkflow();
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: 'n1',
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    act(() => {
      result.current.addNodeToDraft('trigger_webhook');
    });
    expect(h.getDraft()!.nodes).toHaveLength(3);
    expect(h.getDraft()!.edges).toHaveLength(1);
  });

  it('routes updateSelectedNode and updateSelectedNodeConfig through commitHistory with coalescing options', () => {
    const draft = makeWorkflow();
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: 'n1',
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    act(() => {
      result.current.updateSelectedNode({ label: '新标签' }, { coalesceKey: 'node:n1:label' });
    });
    expect(h.commitHistory).toHaveBeenCalledTimes(1);
    expect(h.commitHistory).toHaveBeenLastCalledWith(expect.any(Function), {
      coalesceKey: 'node:n1:label',
    });
    expect(h.getDraft()!.nodes[0].label).toBe('新标签');

    act(() => {
      result.current.updateSelectedNode({ on_error: 'continue' }, true);
    });
    expect(h.commitHistory).toHaveBeenCalledTimes(2);
    expect(h.commitHistory).toHaveBeenLastCalledWith(expect.any(Function), undefined);
    expect(h.getDraft()!.nodes[0].on_error).toBe('continue');

    act(() => {
      result.current.updateSelectedNodeConfig({ cron: '0 6 * * *' });
    });
    expect(h.commitHistory).toHaveBeenCalledTimes(3);
    expect(h.commitHistory).toHaveBeenLastCalledWith(expect.any(Function), {
      coalesceKey: 'node:n1:config:cron',
    });
    expect(h.getDraft()!.nodes[0].config).toEqual({ cron: '0 6 * * *' });

    act(() => {
      result.current.updateSelectedNodeConfig({ dry_run: true });
    });
    expect(h.commitHistory).toHaveBeenCalledTimes(4);
    expect(h.commitHistory).toHaveBeenLastCalledWith(expect.any(Function), undefined);
    expect(h.getDraft()!.nodes[0].config).toEqual({ cron: '0 6 * * *', dry_run: true });
  });

  it('ignores updateSelectedNode and updateSelectedNodeConfig when no node is selected', () => {
    const draft = makeWorkflow();
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: null,
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    act(() => {
      result.current.updateSelectedNode({ label: 'ignored' }, true);
      result.current.updateSelectedNodeConfig({ cron: '* * * * *' });
    });
    expect(h.commitHistory).not.toHaveBeenCalled();
  });

  it('moves nodes only when coordinates change and skips missing or unchanged nodes', () => {
    const draft = makeWorkflow();
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: null,
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    const beforeRef = h.getDraft();
    act(() => {
      result.current.moveNode('n1', 40, 80); // unchanged
    });
    expect(h.getDraft()).toBe(beforeRef);

    act(() => {
      result.current.moveNode('missing-id', 200, 300);
    });
    expect(h.getDraft()).toBe(beforeRef);

    act(() => {
      result.current.moveNode('n1', 150, 220);
    });
    expect(h.getDraft()!.nodes[0]).toMatchObject({ id: 'n1', x: 150, y: 220 });
  });

  it('connects valid nodes while guarding against self-loops, empty IDs, trigger targets, and duplicates', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: 'Trigger',
          x: 40,
          y: 80,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'task_sync',
          label: 'Task',
          x: 320,
          y: 80,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n3',
          kind: 'notify_message',
          label: 'Notify',
          x: 600,
          y: 80,
          config: {},
          on_error: 'stop',
        },
      ],
      edges: [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }],
    });
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: null,
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    // Invalid: empty source/target and self-loop do not even commit
    act(() => {
      result.current.connectNodes('', 'out', 'n2');
      result.current.connectNodes('n1', 'out', '');
      result.current.connectNodes('n2', 'out', 'n2');
    });
    expect(h.commitHistory).not.toHaveBeenCalled();

    // Guarded by connectNodesInDraft: target is trigger, or duplicate edge
    act(() => {
      result.current.connectNodes('n2', 'out', 'n1');
      result.current.connectNodes('n1', 'out', 'n2');
    });
    expect(h.getDraft()!.edges).toHaveLength(1);

    // Valid new edge
    act(() => {
      result.current.connectNodes('n2', 'out', 'n3');
    });
    expect(h.getDraft()!.edges).toHaveLength(2);
    expect(h.getDraft()!.edges[1]).toMatchObject({
      source: 'n2',
      source_port: 'out',
      target: 'n3',
    });
  });

  it('deletes nodes with incident edges, deletes edges, clears matching selection, and runs auto-layout', () => {
    const draft = makeWorkflow({
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: 'Trigger',
          x: 800,
          y: 400,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'task_sync',
          label: 'Task',
          x: 100,
          y: 400,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n3',
          kind: 'notify_message',
          label: 'Notify',
          x: 50,
          y: 50,
          config: {},
          on_error: 'stop',
        },
      ],
      edges: [
        { id: 'e1', source: 'n1', source_port: 'out', target: 'n2' },
        { id: 'e2', source: 'n2', source_port: 'out', target: 'n3' },
      ],
    });
    const h = createHarness(draft);
    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft,
        drives: [],
        tasks: [],
        selectedNodeId: 'n2',
        selectedEdgeId: 'e1',
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    act(() => {
      result.current.handleAutoLayout();
    });
    expect(h.getDraft()!.nodes.find((n) => n.id === 'n1')).toMatchObject({ x: 40, y: 50 });
    expect(h.getDraft()!.nodes.find((n) => n.id === 'n2')?.x).toBeGreaterThan(40);

    act(() => {
      result.current.deleteEdgeById('e1');
    });
    expect(h.getDraft()!.edges.map((e) => e.id)).toEqual(['e2']);
    expect(h.setSelectedEdgeId).toHaveBeenCalledWith(null);

    act(() => {
      result.current.deleteNodeById('n2');
    });
    expect(h.getDraft()!.nodes.map((n) => n.id)).toEqual(['n1', 'n3']);
    expect(h.getDraft()!.edges).toHaveLength(0);
    expect(h.setSelectedNodeId).toHaveBeenCalledWith(null);
  });

  it('clears stale selectedNodeId and selectedEdgeId when draft changes (e.g. via undo/redo)', () => {
    const initialDraft = makeWorkflow();
    const h = createHarness(initialDraft);

    const { rerender } = renderHook(
      ({
        draft,
        selectedNodeId,
        selectedEdgeId,
      }: {
        draft: WorkflowDefinition | null;
        selectedNodeId: string | null;
        selectedEdgeId: string | null;
      }) =>
        useWorkflowGraphActions({
          draft,
          drives: [],
          tasks: [],
          selectedNodeId,
          selectedEdgeId,
          setSelectedNodeId: h.setSelectedNodeId,
          setSelectedEdgeId: h.setSelectedEdgeId,
          setRightMode: h.setRightMode,
          commitHistory: h.commitHistory,
        }),
      {
        initialProps: {
          draft: initialDraft,
          selectedNodeId: 'n2',
          selectedEdgeId: 'e1',
        },
      }
    );

    expect(h.setSelectedNodeId).not.toHaveBeenCalled();
    expect(h.setSelectedEdgeId).not.toHaveBeenCalled();

    const afterUndo = makeWorkflow({
      nodes: [initialDraft.nodes[0]],
      edges: [],
    });
    rerender({ draft: afterUndo, selectedNodeId: 'n2', selectedEdgeId: 'e1' });

    expect(h.setSelectedNodeId).toHaveBeenCalledWith(null);
    expect(h.setSelectedEdgeId).toHaveBeenCalledWith(null);
  });

  it('treats deleting missing node/edge IDs and auto-layout on empty graph as no-ops', () => {
    const emptyDraft = makeWorkflow({ nodes: [], edges: [] });
    const h = createHarness(emptyDraft);

    const { result } = renderHook(() =>
      useWorkflowGraphActions({
        draft: emptyDraft,
        drives: [],
        tasks: [],
        selectedNodeId: null,
        selectedEdgeId: null,
        setSelectedNodeId: h.setSelectedNodeId,
        setSelectedEdgeId: h.setSelectedEdgeId,
        setRightMode: h.setRightMode,
        commitHistory: h.commitHistory,
      })
    );

    const beforeRef = h.getDraft();
    act(() => {
      result.current.deleteNodeById('missing-node');
      result.current.deleteEdgeById('missing-edge');
      result.current.handleAutoLayout();
    });

    expect(h.getDraft()).toBe(beforeRef);
  });
});
