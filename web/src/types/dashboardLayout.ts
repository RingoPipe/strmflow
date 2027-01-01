export type DashboardDeviceProfile = 'desktop' | 'mobile';

export type DashboardWidgetSize = 'S' | 'M' | 'L' | 'full';

export type DashboardWidgetGroup = 'core' | 'media' | 'ops';

export type DashboardWidgetType =
  | 'hero'
  | 'attention'
  | 'active-jobs'
  | 'posters'
  | 'recent-added'
  | 'recent-deleted'
  | 'activity-merged'
  | 'drive-channels'
  | 'pool-health'
  | 'sync-batches'
  | 'mount-probe'
  | 'quick-actions';

export interface DashboardWidgetVariantOption {
  id: string;
  label: string;
}

export interface DashboardWidgetMeta {
  type: DashboardWidgetType;
  group: DashboardWidgetGroup;
  name: string;
  description: string;
  allowedSizes: readonly DashboardWidgetSize[];
  defaultSize: DashboardWidgetSize;
  variants: readonly DashboardWidgetVariantOption[];
  defaultVariant: string;
}

export interface DashboardWidgetInstance {
  uid: string;
  type: DashboardWidgetType;
  size: DashboardWidgetSize;
  variant: string;
}

export interface DashboardLayoutConfig {
  version: 1;
  desktop: DashboardWidgetInstance[];
  mobile: DashboardWidgetInstance[];
}

export type DashboardPresetId = 'classic' | 'compact-ops' | 'minimal-monitor';
