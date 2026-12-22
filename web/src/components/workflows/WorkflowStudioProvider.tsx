import type { ReactNode } from 'react';
import { WorkflowStudioContext, type WorkflowStudioContextValue } from './workflowStudioContext';

export function WorkflowStudioProvider({
  value,
  children,
}: {
  value: WorkflowStudioContextValue;
  children: ReactNode;
}) {
  return <WorkflowStudioContext.Provider value={value}>{children}</WorkflowStudioContext.Provider>;
}
