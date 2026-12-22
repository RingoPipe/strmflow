import type { ReactNode } from 'react';
import { TasksListContext, type TasksListContextValue } from './tasksListContext';

export function TasksListProvider({
  value,
  children,
}: {
  value: TasksListContextValue;
  children: ReactNode;
}) {
  return <TasksListContext.Provider value={value}>{children}</TasksListContext.Provider>;
}
