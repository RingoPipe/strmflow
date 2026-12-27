import type {
  DashboardDeviceProfile,
  DashboardLayoutConfig,
  DashboardPresetId,
  DashboardWidgetInstance,
} from '../../../types/dashboardLayout';

export interface DashboardPresetMeta {
  id: DashboardPresetId;
  label: string;
  description: string;
  desktop: readonly DashboardWidgetInstance[];
  mobile: readonly DashboardWidgetInstance[];
}

export const DASHBOARD_PRESETS: Record<DashboardPresetId, DashboardPresetMeta> = {
  classic: {
    id: 'classic',
    label: '经典默认',
    description: '保留光晕核心卡、点阵待命卡、海报墙与新增/删除双列动态',
    desktop: [
      { uid: 'desktop-hero', type: 'hero', size: 'L', variant: 'aura' },
      { uid: 'desktop-attention', type: 'attention', size: 'S', variant: 'standard' },
      { uid: 'desktop-posters', type: 'posters', size: 'full', variant: 'strip' },
      { uid: 'desktop-recent-added', type: 'recent-added', size: 'M', variant: 'detailed' },
      { uid: 'desktop-recent-deleted', type: 'recent-deleted', size: 'M', variant: 'detailed' },
    ],
    mobile: [
      { uid: 'mobile-hero', type: 'hero', size: 'full', variant: 'strip' },
      { uid: 'mobile-attention', type: 'attention', size: 'full', variant: 'compact' },
      { uid: 'mobile-posters', type: 'posters', size: 'full', variant: 'compact' },
      { uid: 'mobile-activity-merged', type: 'activity-merged', size: 'full', variant: 'compact' },
    ],
  },
  'compact-ops': {
    id: 'compact-ops',
    label: '紧凑运维',
    description: '合并动态单卡搭配云盘索引分布、后台任务与快捷运维入口',
    desktop: [
      { uid: 'ops-hero', type: 'hero', size: 'L', variant: 'aura' },
      { uid: 'ops-attention', type: 'attention', size: 'S', variant: 'standard' },
      { uid: 'ops-posters', type: 'posters', size: 'full', variant: 'compact' },
      { uid: 'ops-activity-merged', type: 'activity-merged', size: 'L', variant: 'compact' },
      { uid: 'ops-drive-channels', type: 'drive-channels', size: 'S', variant: 'bars' },
      { uid: 'ops-active-jobs', type: 'active-jobs', size: 'M', variant: 'progress' },
      { uid: 'ops-quick-actions', type: 'quick-actions', size: 'S', variant: 'grid' },
    ],
    mobile: [
      { uid: 'ops-m-hero', type: 'hero', size: 'full', variant: 'strip' },
      { uid: 'ops-m-jobs', type: 'active-jobs', size: 'full', variant: 'progress' },
      { uid: 'ops-m-quick', type: 'quick-actions', size: 'full', variant: 'grid' },
      { uid: 'ops-m-activity', type: 'activity-merged', size: 'full', variant: 'compact' },
    ],
  },
  'minimal-monitor': {
    id: 'minimal-monitor',
    label: '极简监控',
    description: '无海报墙干扰，聚焦精密指标条、号池健康、挂载探针与批次节拍',
    desktop: [
      { uid: 'min-hero', type: 'hero', size: 'full', variant: 'strip' },
      { uid: 'min-pool', type: 'pool-health', size: 'S', variant: 'summary' },
      { uid: 'min-mount', type: 'mount-probe', size: 'S', variant: 'list' },
      { uid: 'min-batches', type: 'sync-batches', size: 'S', variant: 'pulse' },
      { uid: 'min-activity', type: 'activity-merged', size: 'L', variant: 'compact' },
      { uid: 'min-channels', type: 'drive-channels', size: 'S', variant: 'bars' },
    ],
    mobile: [
      { uid: 'min-m-hero', type: 'hero', size: 'full', variant: 'strip' },
      { uid: 'min-m-pool', type: 'pool-health', size: 'full', variant: 'summary' },
      { uid: 'min-m-mount', type: 'mount-probe', size: 'full', variant: 'grid' },
      { uid: 'min-m-batches', type: 'sync-batches', size: 'full', variant: 'pulse' },
    ],
  },
};

export const DASHBOARD_PRESET_LIST: readonly DashboardPresetMeta[] = [
  DASHBOARD_PRESETS.classic,
  DASHBOARD_PRESETS['compact-ops'],
  DASHBOARD_PRESETS['minimal-monitor'],
];

function cloneList(list: readonly DashboardWidgetInstance[]): DashboardWidgetInstance[] {
  return list.map((item) => ({ ...item }));
}

export function getPresetWidgetsForProfile(
  presetId: DashboardPresetId,
  profile: DashboardDeviceProfile
): DashboardWidgetInstance[] {
  const preset = DASHBOARD_PRESETS[presetId] ?? DASHBOARD_PRESETS.classic;
  return cloneList(preset[profile]);
}

export function getDefaultDashboardLayout(): DashboardLayoutConfig {
  return {
    version: 1,
    desktop: cloneList(DASHBOARD_PRESETS.classic.desktop),
    mobile: cloneList(DASHBOARD_PRESETS.classic.mobile),
  };
}
