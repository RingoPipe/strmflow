import { useCallback, useState } from 'react';
import type { WorkflowRightMode } from './types';

export function useWorkflowStudioUiState() {
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [showTemplates, setShowTemplates] = useState(false);
  const [rightMode, setRightMode] = useState<WorkflowRightMode>('inspector');
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);

  const handleResetSelection = useCallback(() => {
    setSelectedNodeId(null);
    setSelectedEdgeId(null);
  }, []);

  const handleWorkflowCreated = useCallback(() => {
    setShowTemplates(false);
  }, []);

  const handleShowRuns = useCallback(() => {
    setRightMode('runs');
  }, []);

  const handleToggleTemplates = useCallback(() => {
    setShowTemplates((v) => !v);
  }, []);

  const handleSelectNodeFromCanvas = useCallback((id: string | null) => {
    setSelectedNodeId(id);
    if (id) setRightMode('inspector');
  }, []);

  const handleSelectNode = useCallback((id: string) => {
    setSelectedNodeId(id);
  }, []);

  const handleToggleLeft = useCallback(() => {
    setLeftCollapsed((v) => !v);
  }, []);

  const handleToggleRight = useCallback(() => {
    setRightCollapsed((v) => !v);
  }, []);

  return {
    selectedNodeId,
    selectedEdgeId,
    showTemplates,
    rightMode,
    leftCollapsed,
    rightCollapsed,
    setSelectedNodeId,
    setSelectedEdgeId,
    setRightMode,
    handleResetSelection,
    handleWorkflowCreated,
    handleShowRuns,
    handleToggleTemplates,
    handleSelectNodeFromCanvas,
    handleSelectNode,
    handleToggleLeft,
    handleToggleRight,
  };
}
