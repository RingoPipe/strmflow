import type { TabPanelProps } from './types';

export function TabPanel({
  id,
  labelledBy,
  hidden = false,
  className = '',
  children,
}: TabPanelProps) {
  if (hidden) return null;
  return (
    <div
      key={id}
      id={id}
      role="tabpanel"
      aria-labelledby={labelledBy}
      tabIndex={0}
      className={`min-w-0 w-full max-w-full animate-tab-enter ${className}`.trim()}
    >
      {children}
    </div>
  );
}
