import type { ReactNode } from 'react';
import { WorkflowCanvasContext, type WorkflowCanvasContextValue } from './workflowCanvasContext';

export function WorkflowCanvasProvider({
  value,
  children,
}: {
  value: WorkflowCanvasContextValue;
  children: ReactNode;
}) {
  return <WorkflowCanvasContext.Provider value={value}>{children}</WorkflowCanvasContext.Provider>;
}
