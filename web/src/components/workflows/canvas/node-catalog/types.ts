import type React from 'react';

export interface NodeMeta {
  kind: string;
  label: string;
  category: 'trigger' | 'control' | 'core' | 'ext';
  categoryLabel: string;
  accent: string;
  badgeCls: string;
  icon: React.ComponentType<{ className?: string }>;
  defaultConfig: Record<string, unknown>;
}
