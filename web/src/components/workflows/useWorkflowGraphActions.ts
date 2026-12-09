import { useCallback, useEffect } from 'react';
import type { DriveRecord, SyncTask, WorkflowDefinition, WorkflowNode } from '../../types';
import { autoLayoutGraph } from '../../utils/workflowHelpers';
import type { WorkflowRightMode } from './types';
import {
  appendNodeToDraft,
  connectNodesInDraft,
  createNodeForDraft,
} from './workflowEditorHelpers';

export interface UseWorkflowGraphActionsOptions {
  draft: WorkflowDefinition | null;
  drives: DriveRecord[];
  tasks: SyncTask[];
  selectedNodeId: string | null;
  selectedEdgeId: string | null;
  setSelectedNodeId: (id: string | null) => void;
  setSelectedEdgeId: (id: string | null) => void;
  setRightMode: (mode: WorkflowRightMode) => void;
  commitHistory: (updater: (prev: WorkflowDefinition) => WorkflowDefinition) => void;
  updatePresent: (updater: (prev: WorkflowDefinition) => WorkflowDefinition) => void;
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
  updatePresent,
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
    (patch: Partial<WorkflowNode>, pushHistory = false) => {
      if (!selectedNodeId) return;
      const apply = pushHistory ? commitHistory : updatePresent;
      apply((prev) => ({
        ...prev,
        nodes: prev.nodes.map((n) => (n.id === selectedNodeId ? { ...n, ...patch } : n)),
      }));
    },
    [selectedNodeId, commitHistory, updatePresent]
  );

  const updateSelectedNodeConfig = useCallback(
    (patch: Record<string, unknown>) => {
      if (!selectedNodeId) return;
      updatePresent((prev) => ({
        ...prev,
        nodes: prev.nodes.map((n) =>
          n.id === selectedNodeId ? { ...n, config: { ...n.config, ...patch } } : n
        ),
      }));
    },
    [selectedNodeId, updatePresent]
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
      commitHistory((prev) => ({
        ...prev,
        nodes: prev.nodes.filter((n) => n.id !== id),
        edges: prev.edges.filter((e) => e.source !== id && e.target !== id),
      }));
      if (selectedNodeId === id) setSelectedNodeId(null);
    },
    [commitHistory, selectedNodeId, setSelectedNodeId]
  );

  const deleteEdgeById = useCallback(
    (id: string) => {
      commitHistory((prev) => ({
        ...prev,
        edges: prev.edges.filter((e) => e.id !== id),
      }));
      if (selectedEdgeId === id) setSelectedEdgeId(null);
    },
    [commitHistory, selectedEdgeId, setSelectedEdgeId]
  );

  const handleAutoLayout = useCallback(() => {
    commitHistory((prev) => ({
      ...prev,
      nodes: autoLayoutGraph(prev.nodes, prev.edges),
    }));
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
