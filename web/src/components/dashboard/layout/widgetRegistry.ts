import type {
  DashboardDeviceProfile,
  DashboardWidgetGroup,
  DashboardWidgetInstance,
  DashboardWidgetMeta,
  DashboardWidgetSize,
  DashboardWidgetType,
} from '../../../types/dashboardLayout';

export interface WidgetSizeSpec {
  size: DashboardWidgetSize;
  label: string;
  minWidth: number;
  weight: number;
  forceOwnRow?: boolean;
}

export const WIDGET_SIZE_SPECS: Record<DashboardWidgetSize, WidgetSizeSpec> = {
  S: { size: 'S', label: '小', minWidth: 260, weight: 1 },
  M: { size: 'M', label: '中', minWidth: 360, weight: 1.5 },
  L: { size: 'L', label: '宽', minWidth: 520, weight: 2 },
  full: { size: 'full', label: '独占', minWidth: 99999, weight: 1, forceOwnRow: true },
};

export const WIDGET_GROUP_LABELS: Record<DashboardWidgetGroup, string> = {
  core: '核心运行',
  media: '媒体与动态',
  ops: '通道与运维',
};

export const WIDGET_GROUP_ORDER: readonly DashboardWidgetGroup[] = ['core', 'media', 'ops'];

export const DASHBOARD_WIDGET_REGISTRY: Record<DashboardWidgetType, DashboardWidgetMeta> = {
  hero: {
    type: 'hero',
    group: 'core',
    name: '核心指标概览',
    description: '展示 Emby 规模、今日媒体变更与 Push 通道在线状态',
    allowedSizes: ['L', 'full'],
    defaultSize: 'L',
    variants: [
      { id: 'aura', label: '光晕大卡' },
      { id: 'strip', label: '精密指标条' },
      { id: 'cards', label: '三卡分立' },
    ],
    defaultVariant: 'aura',
  },
  attention: {
    type: 'attention',
    group: 'core',
    name: '需要处理',
    description: '汇总熔断审批、掉盘告警、失效账号与通道到期提醒',
    allowedSizes: ['S', 'M', 'full'],
    defaultSize: 'S',
    variants: [
      { id: 'standard', label: '标准待命' },
      { id: 'compact', label: '紧凑列表' },
    ],
    defaultVariant: 'standard',
  },
  'active-jobs': {
    type: 'active-jobs',
    group: 'core',
    name: '后台运行任务',
    description: '实时监控同步与重名整合任务进度，支持暂停、继续与安全停止',
    allowedSizes: ['S', 'M', 'L', 'full'],
    defaultSize: 'M',
    variants: [
      { id: 'progress', label: '进度控制' },
      { id: 'minimal', label: '精简状态' },
    ],
    defaultVariant: 'progress',
  },
  posters: {
    type: 'posters',
    group: 'media',
    name: '媒体库海报墙',
    description: '展示 Emby 最新入库海报，支持按媒体库筛选与快速直达',
    allowedSizes: ['L', 'full'],
    defaultSize: 'full',
    variants: [
      { id: 'strip', label: '单行横滑' },
      { id: 'compact', label: '紧凑预览带' },
      { id: 'grid', label: '网格展开' },
    ],
    defaultVariant: 'strip',
  },
  'recent-added': {
    type: 'recent-added',
    group: 'media',
    name: '最近新增与洗版',
    description: '独立卡片，可与最近删除并排构成经典双列动态',
    allowedSizes: ['S', 'M', 'L', 'full'],
    defaultSize: 'M',
    variants: [
      { id: 'detailed', label: '详尽视图' },
      { id: 'compact', label: '图标紧凑' },
    ],
    defaultVariant: 'detailed',
  },
  'recent-deleted': {
    type: 'recent-deleted',
    group: 'media',
    name: '最近删除与清理',
    description: '独立卡片，追踪单集移除、目录清理与同名保护记录',
    allowedSizes: ['S', 'M', 'L', 'full'],
    defaultSize: 'M',
    variants: [
      { id: 'detailed', label: '详尽视图' },
      { id: 'compact', label: '图标紧凑' },
    ],
    defaultVariant: 'detailed',
  },
  'activity-merged': {
    type: 'activity-merged',
    group: 'media',
    name: '入库与变更（合并）',
    description: '单卡内通过标签切换全部、新增与删除记录，更节省桌面空间',
    allowedSizes: ['M', 'L', 'full'],
    defaultSize: 'L',
    variants: [
      { id: 'detailed', label: '详尽视图' },
      { id: 'compact', label: '图标紧凑' },
    ],
    defaultVariant: 'compact',
  },
  'drive-channels': {
    type: 'drive-channels',
    group: 'ops',
    name: '云盘通道与索引',
    description: '单色占比阶梯条展示各共享盘索引规模与 Watch 通道状态',
    allowedSizes: ['S', 'M', 'full'],
    defaultSize: 'S',
    variants: [
      { id: 'bars', label: '占比明细' },
      { id: 'chips', label: '通道矩阵' },
    ],
    defaultVariant: 'bars',
  },
  'pool-health': {
    type: 'pool-health',
    group: 'ops',
    name: '号池与凭据健康',
    description: '环形健康度仪表盘，统计 OAuth/SA 可用率、冷却与限流状态',
    allowedSizes: ['S', 'M', 'full'],
    defaultSize: 'S',
    variants: [
      { id: 'summary', label: '健康概览' },
      { id: 'breakdown', label: '号池明细' },
    ],
    defaultVariant: 'summary',
  },
  'sync-batches': {
    type: 'sync-batches',
    group: 'ops',
    name: '同步批次节拍',
    description: '展示近期同步批次的变更脉冲条、执行耗时与异常概况',
    allowedSizes: ['S', 'M', 'L', 'full'],
    defaultSize: 'M',
    variants: [
      { id: 'pulse', label: '脉冲节拍' },
      { id: 'list', label: '批次清单' },
    ],
    defaultVariant: 'pulse',
  },
  'mount-probe': {
    type: 'mount-probe',
    group: 'ops',
    name: '挂载与服务探针',
    description: '聚合掉盘检测规则与 Rclone、Alist、Emby 等联动实例状态',
    allowedSizes: ['S', 'M', 'full'],
    defaultSize: 'S',
    variants: [
      { id: 'list', label: '规则列表' },
      { id: 'grid', label: '紧凑格栅' },
    ],
    defaultVariant: 'list',
  },
  'quick-actions': {
    type: 'quick-actions',
    group: 'ops',
    name: '快捷运维入口',
    description: '一键触发全盘增量同步、打开待办审批或直达高频运维页面',
    allowedSizes: ['S', 'M', 'full'],
    defaultSize: 'S',
    variants: [
      { id: 'grid', label: '网格按钮' },
      { id: 'inline', label: '单行工具条' },
    ],
    defaultVariant: 'grid',
  },
};

export const ALL_WIDGET_TYPES: readonly DashboardWidgetType[] = Object.keys(
  DASHBOARD_WIDGET_REGISTRY
) as DashboardWidgetType[];

export function isWidgetType(value: unknown): value is DashboardWidgetType {
  return (
    typeof value === 'string' &&
    Object.prototype.hasOwnProperty.call(DASHBOARD_WIDGET_REGISTRY, value)
  );
}

export function isWidgetSize(value: unknown): value is DashboardWidgetSize {
  return value === 'S' || value === 'M' || value === 'L' || value === 'full';
}

export function getWidgetMeta(type: DashboardWidgetType): DashboardWidgetMeta {
  return DASHBOARD_WIDGET_REGISTRY[type];
}

export function normalizeWidgetSize(
  type: DashboardWidgetType,
  rawSize: unknown,
  profile: DashboardDeviceProfile
): DashboardWidgetSize {
  if (profile === 'mobile') {
    return 'full';
  }
  const meta = DASHBOARD_WIDGET_REGISTRY[type];
  if (isWidgetSize(rawSize) && meta.allowedSizes.includes(rawSize)) {
    return rawSize;
  }
  return meta.defaultSize;
}

export function normalizeWidgetVariant(type: DashboardWidgetType, rawVariant: unknown): string {
  const meta = DASHBOARD_WIDGET_REGISTRY[type];
  if (typeof rawVariant === 'string' && meta.variants.some((item) => item.id === rawVariant)) {
    return rawVariant;
  }
  return meta.defaultVariant;
}

let uidSequence = 0;

export function createWidgetInstance(
  type: DashboardWidgetType,
  profile: DashboardDeviceProfile,
  overrides?: Partial<Pick<DashboardWidgetInstance, 'uid' | 'size' | 'variant'>>
): DashboardWidgetInstance {
  uidSequence += 1;
  return {
    uid: overrides?.uid?.trim() || `${profile}-${type}-${uidSequence}`,
    type,
    size: normalizeWidgetSize(type, overrides?.size, profile),
    variant: normalizeWidgetVariant(type, overrides?.variant),
  };
}
