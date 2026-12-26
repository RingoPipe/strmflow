import { useCallback, useEffect } from 'react';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition, WorkflowNode } from '../../types/workflows';
import { autoLayoutGraph } from '../../utils/workflowHelpers';
import type { WorkflowRightMode } from './types';
import type { CommitHistoryOptions } from './useWorkflowHistory';
import {
  appendNodeToDraft,
  connectNodesInDraft,
  createNodeForDraft,
} from './workflowEditorHelpers';

interface UseWorkflowGraphActionsOptions {
  draft: WorkflowDefinition | null;
  drives: DriveRecord[];
  tasks: SyncTask[];
  selectedNodeId: string | null;
  selectedEdgeId: string | null;
  setSelectedNodeId: (id: string | null) => void;
  setSelectedEdgeId: (id: string | null) => void;
  setRightMode: (mode: WorkflowRightMode) => void;
  commitHistory: (
    updater: (prev: WorkflowDefinition) => WorkflowDefinition,
    options?: CommitHistoryOptions
  ) => void;
}

export function useWorkflowGraphActions({
  draft,
  drives,
  tasks,
  selectedNodeId,
  selectedEdgeId,
  setSelectedNodeId,
  setSelectedEdgeId,
  setRightMode,
  commitHistory,
}: UseWorkflowGraphActionsOptions) {
  // Clear selection if undo/redo removes the selected node or edge
  useEffect(() => {
    if (!draft) return;
    if (selectedNodeId && !draft.nodes.some((n) => n.id === selectedNodeId)) {
      setSelectedNodeId(null);
    }
    if (selectedEdgeId && !draft.edges.some((e) => e.id === selectedEdgeId)) {
      setSelectedEdgeId(null);
    }
  }, [draft, selectedNodeId, selectedEdgeId, setSelectedNodeId, setSelectedEdgeId]);

  const addNodeToDraft = useCallback(
    (kind: string) => {
      if (!draft) return;
      const newNode = createNodeForDraft(draft, kind, drives, tasks);
      commitHistory((prev) => appendNodeToDraft(prev, newNode, selectedNodeId));
      setSelectedNodeId(newNode.id);
      setRightMode('inspector');
    },
    [draft, drives, tasks, selectedNodeId, commitHistory, setSelectedNodeId, setRightMode]
  );

  const updateSelectedNode = useCallback(
    (patch: Partial<WorkflowNode>, options?: boolean | CommitHistoryOptions) => {
      if (!selectedNodeId) return;
      const commitOptions = typeof options === 'object' && options !== null ? options : undefined;
      commitHistory(
        (prev) => ({
          ...prev,
          nodes: prev.nodes.map((n) => (n.id === selectedNodeId ? { ...n, ...patch } : n)),
        }),
        commitOptions
      );
    },
    [selectedNodeId, commitHistory]
  );

  const updateSelectedNodeConfig = useCallback(
    (patch: Record<string, unknown>) => {
      if (!selectedNodeId) return;
      const entries = Object.entries(patch);
      const coalesceKey =
        entries.length === 1 && typeof entries[0][1] === 'string'
          ? `node:${selectedNodeId}:config:${entries[0][0]}`
          : undefined;
      commitHistory(
        (prev) => ({
          ...prev,
          nodes: prev.nodes.map((n) =>
            n.id === selectedNodeId ? { ...n, config: { ...n.config, ...patch } } : n
          ),
        }),
        coalesceKey ? { coalesceKey } : undefined
      );
    },
    [selectedNodeId, commitHistory]
  );

  const moveNode = useCallback(
    (id: string, x: number, y: number) => {
      commitHistory((prev) => {
        const cur = prev.nodes.find((n) => n.id === id);
        if (!cur || (cur.x === x && cur.y === y)) return prev;
        return {
          ...prev,
          nodes: prev.nodes.map((n) => (n.id === id ? { ...n, x, y } : n)),
        };
      });
    },
    [commitHistory]
  );

  const connectNodes = useCallback(
    (source: string, sourcePort: string, target: string) => {
      if (!source || !target || source === target) return;
      commitHistory((prev) => connectNodesInDraft(prev, source, sourcePort, target));
    },
    [commitHistory]
  );

  const deleteNodeById = useCallback(
    (id: string) => {
      commitHistory((prev) => {
        if (!prev.nodes.some((n) => n.id === id)) return prev;
        return {
          ...prev,
          nodes: prev.nodes.filter((n) => n.id !== id),
          edges: prev.edges.filter((e) => e.source !== id && e.target !== id),
        };
      });
      if (selectedNodeId === id) setSelectedNodeId(null);
    },
    [commitHistory, selectedNodeId, setSelectedNodeId]
  );

  const deleteEdgeById = useCallback(
    (id: string) => {
      commitHistory((prev) => {
        if (!prev.edges.some((e) => e.id === id)) return prev;
        return {
          ...prev,
          edges: prev.edges.filter((e) => e.id !== id),
        };
      });
      if (selectedEdgeId === id) setSelectedEdgeId(null);
    },
    [commitHistory, selectedEdgeId, setSelectedEdgeId]
  );

  const handleAutoLayout = useCallback(() => {
    commitHistory((prev) => {
      if (prev.nodes.length === 0) return prev;
      return {
        ...prev,
        nodes: autoLayoutGraph(prev.nodes, prev.edges),
      };
    });
  }, [commitHistory]);

  return {
    addNodeToDraft,
    updateSelectedNode,
    updateSelectedNodeConfig,
    moveNode,
    connectNodes,
    deleteNodeById,
    deleteEdgeById,
    handleAutoLayout,
  };
}
