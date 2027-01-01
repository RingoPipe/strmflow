import { useMemo, useRef } from 'react';
import { LayoutGrid, RotateCcw, Save, SlidersHorizontal, Trash2 } from 'lucide-react';
import type { ModuleTabKey } from '../types/common';
import type { OverviewResp } from '../types/dashboard';
import type { DashboardWidgetInstance, DashboardWidgetSize } from '../types/dashboardLayout';
import {
  useAccountsDomain,
  useAppConfig,
  useApprovals,
  useDrives,
  useTasks,
} from '../stores/appDomainsStore';
import { useOverview } from '../stores/overviewStore';
import { PageHeader } from './ui/PageHeader';
import { FloatingActionDock } from './ui/PrecisionPrimitives';
import { btnPrimaryCls, btnSecondaryCls } from './ui/styles';
import { computeMediaMetrics, countActiveIntegrations } from './dashboard/dashboardHelpers';
import { buildAttentionItems, getHeroStatusMeta } from './dashboard/dashboardKpiHelpers';
import { DashboardEditToolbar } from './dashboard/layout/DashboardEditToolbar';
import { DashboardWidgetFrame } from './dashboard/layout/DashboardWidgetFrame';
import { packWidgetsIntoFluidRows } from './dashboard/layout/layoutPacker';
import { useDashboardLayout } from './dashboard/layout/useDashboardLayout';
import { useFluidCanvasWidth } from './dashboard/layout/useFluidCanvasWidth';
import { useWidgetPointerDrag } from './dashboard/layout/useWidgetPointerDrag';
import { WIDGET_SIZE_SPECS } from './dashboard/layout/widgetRegistry';
import { WidgetWarehouseRail } from './dashboard/layout/WidgetWarehouseRail';
import { useDashboardMedia } from './dashboard/useDashboardMedia';
import {
  DashboardWidgetRenderer,
  type DashboardWidgetDataBundle,
} from './dashboard/widgets/DashboardWidgetRenderer';

interface DashboardPanelProps {
  overview?: OverviewResp | null;
  onOpenApprovalsModal?: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
}

type PackedCanvasItem =
  | {
      kind: 'widget';
      uid: string;
      size: DashboardWidgetSize;
      widget: DashboardWidgetInstance;
      sourceIndex: number;
    }
  | {
      kind: 'ghost';
      uid: string;
      size: DashboardWidgetSize;
      label: string;
    };

export function DashboardPanel({
  overview: overviewProp,
  onOpenApprovalsModal,
  onNavigate,
}: DashboardPanelProps) {
  const storeOverview = useOverview();
  const overview = overviewProp !== undefined ? overviewProp : storeOverview;
  const config = useAppConfig();
  const drives = useDrives();
  const tasks = useTasks();
  const approvals = useApprovals();
  const { accounts, pools, accountHealth } = useAccountsDomain();
  const { mediaData, loadingMedia, mediaError, triggerMediaPoll } = useDashboardMedia();

  const layout = useDashboardLayout();
  const canvasRef = useRef<HTMLDivElement>(null);
  const warehouseRef = useRef<HTMLElement>(null);

  const isMobilePreviewFrame =
    layout.isEditing && layout.activeProfile === 'mobile' && !layout.isMobileViewport;
  const measuredCanvasWidth = useFluidCanvasWidth(
    canvasRef,
    layout.activeProfile === 'mobile' ? 390 : 1200
  );
  const effectiveCanvasWidth =
    layout.activeProfile === 'mobile' ? Math.min(measuredCanvasWidth, 390) : measuredCanvasWidth;

  const { dragState, startCanvasDrag, startWarehouseDrag } = useWidgetPointerDrag({
    enabled: layout.isEditing,
    canvasRef,
    warehouseRef,
    onInsert: layout.addWidget,
    onReorder: layout.reorderWidget,
    onRemove: layout.removeWidget,
  });

  const { totalSeries, totalEpisodes, totalMovies, allLibraries } = useMemo(
    () => computeMediaMetrics(mediaData),
    [mediaData]
  );
  const activeIntegrations = useMemo(
    () => (config ? countActiveIntegrations(config) : 0),
    [config]
  );

  const failedMounts = overview?.failed_mounts;
  const watchAlerts = overview?.watch_alerts;
  const recentFailedWorkflows = overview?.recent_failed_workflows;
  const overviewTotalDrives = overview?.total_drives;
  const isOverviewLoaded = overview !== null;

  const attentionItems = useMemo(() => {
    if (!config) return [];
    const attentionOverview = isOverviewLoaded
      ? ({
          failed_mounts: failedMounts,
          watch_alerts: watchAlerts,
          recent_failed_workflows: recentFailedWorkflows,
          total_drives: overviewTotalDrives ?? 0,
        } as OverviewResp)
      : null;

    return buildAttentionItems({
      overview: attentionOverview,
      config,
      mediaData,
      drives,
      tasks,
      approvals,
      accountHealth,
      loadingMedia,
      loadingOverview: !isOverviewLoaded,
      onNavigate,
      onOpenApprovalsModal,
    });
  }, [
    accountHealth,
    approvals,
    config,
    drives,
    failedMounts,
    isOverviewLoaded,
    loadingMedia,
    mediaData,
    onNavigate,
    onOpenApprovalsModal,
    overviewTotalDrives,
    recentFailedWorkflows,
    tasks,
    watchAlerts,
  ]);

  const statusMeta = useMemo(() => getHeroStatusMeta(attentionItems), [attentionItems]);

  const displayItems = useMemo<PackedCanvasItem[]>(() => {
    const base: PackedCanvasItem[] = layout.activeWidgets.map((widget, sourceIndex) => ({
      kind: 'widget',
      uid: widget.uid,
      size: layout.activeProfile === 'mobile' ? 'full' : widget.size,
      widget,
      sourceIndex,
    }));

    if (!dragState || dragState.overWarehouse) {
      return base;
    }

    const withoutDragged =
      dragState.source === 'canvas' && dragState.uid
        ? base.filter((item) => item.uid !== dragState.uid)
        : base;

    const clamped = Math.max(0, Math.min(withoutDragged.length, dragState.insertIndex));
    const ghost: PackedCanvasItem = {
      kind: 'ghost',
      uid: '__drag_ghost__',
      size: layout.activeProfile === 'mobile' ? 'full' : dragState.size,
      label: dragState.label,
    };
    const next = [...withoutDragged];
    next.splice(clamped, 0, ghost);
    return next;
  }, [dragState, layout.activeProfile, layout.activeWidgets]);

  const fluidRows = useMemo(
    () =>
      packWidgetsIntoFluidRows(displayItems, effectiveCanvasWidth, {
        gap: 16,
        maxPerRow: 3,
        singleColumnThreshold: 580,
      }),
    [displayItems, effectiveCanvasWidth]
  );

  if (!config) return null;

  const dataBundle: DashboardWidgetDataBundle = {
    overview,
    config,
    mediaData,
    drives,
    accounts,
    pools,
    accountHealth,
    loadingMedia,
    loadingOverview: overview === null,
    totalSeries,
    totalEpisodes,
    totalMovies,
    allLibraries,
    activeIntegrations,
    attentionItems,
    statusMeta,
    pendingApprovalsCount: approvals.length,
    onNavigate,
    onOpenApprovalsModal,
  };

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-6 pb-6 sm:pb-8">
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {layout.announcement}
      </div>

      <PageHeader
        title="仪表盘"
        description="实时监控云盘目录树索引、STRM 编排任务与 Emby 媒体入库动态"
        actions={
          <DashboardEditToolbar
            isEditing={layout.isEditing}
            saving={layout.saving}
            activeProfile={layout.activeProfile}
            isDirty={layout.isDirty}
            onEnterEdit={layout.enterEdit}
            onSaveAndExit={layout.saveAndExit}
            onChangeProfile={layout.setEditingProfile}
            onApplyPreset={layout.applyPreset}
            onSyncMobileFromDesktop={layout.syncMobileFromDesktop}
            onClearActiveProfile={layout.clearActiveProfile}
            onImportLayout={layout.importLayout}
            getExportJson={layout.getExportJson}
          />
        }
      />

      {mediaError && (
        <div
          role="alert"
          aria-live="assertive"
          className="rounded-xl border border-border-default bg-surface-card px-4 py-3 flex flex-wrap items-center justify-between gap-3 text-xs text-ink-secondary"
        >
          <div className="min-w-0 flex items-center gap-2">
            <span
              aria-hidden="true"
              className="h-1.5 w-1.5 rounded-full shrink-0 bg-surface-danger-solid"
            />
            <span className="truncate" title={mediaError}>
              媒体数据加载失败：{mediaError}
            </span>
          </div>
          <button
            type="button"
            onClick={() => triggerMediaPoll(true)}
            className={`${btnSecondaryCls} shrink-0`}
          >
            重试
          </button>
        </div>
      )}

      <div className={layout.isEditing ? 'flex flex-col lg:flex-row items-start gap-5' : 'block'}>
        <div className="flex-1 min-w-0 w-full">
          <div
            ref={canvasRef}
            data-testid="dashboard-fluid-canvas"
            className={
              isMobilePreviewFrame
                ? 'max-w-[390px] mx-auto w-full rounded-[28px] border border-border-strong bg-surface-canvas p-3 shadow-card space-y-4'
                : 'space-y-4'
            }
          >
            {isMobilePreviewFrame && (
              <div className="flex items-center justify-between px-1 pb-1 text-[11px] font-medium text-ink-muted border-b border-border-subtle">
                <span>手机端画布预览 (390px)</span>
                <span className="tabular-nums">{layout.activeWidgets.length} 个组件</span>
              </div>
            )}

            {fluidRows.length === 0 ? (
              <div className="surface-card rounded-2xl border border-dashed border-border-strong px-6 py-12 text-center space-y-3">
                <span className="inline-flex h-10 w-10 items-center justify-center rounded-xl bg-surface-subtle text-ink-muted">
                  <LayoutGrid className="h-5 w-5" aria-hidden="true" />
                </span>
                <div className="space-y-1">
                  <h2 className="text-sm font-semibold text-ink-primary">当前画布暂无组件</h2>
                  <p className="text-xs text-ink-muted">
                    {layout.isEditing
                      ? '可从右侧组件仓库拖入卡片，或直接套用预设布局'
                      : '点击右上角「自定义布局」添加需要的监控与媒体组件'}
                  </p>
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                  {layout.isEditing ? (
                    <button
                      type="button"
                      onClick={() => layout.applyPreset('classic')}
                      className={btnPrimaryCls}
                    >
                      恢复经典默认布局
                    </button>
                  ) : (
                    <button type="button" onClick={layout.enterEdit} className={btnPrimaryCls}>
                      <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
                      <span>开始自定义布局</span>
                    </button>
                  )}
                </div>
              </div>
            ) : (
              fluidRows.map((row, rowIdx) => {
                const isSingleInRow = row.length === 1;
                return (
                  <div
                    key={row.map((item) => item.uid).join('|') || `row-${rowIdx}`}
                    className={isSingleInRow ? 'w-full' : 'flex items-stretch gap-4 w-full'}
                  >
                    {row.map((item) => {
                      const spec = WIDGET_SIZE_SPECS[item.size] ?? WIDGET_SIZE_SPECS.M;

                      if (item.kind === 'ghost') {
                        return (
                          <div
                            key={item.uid}
                            aria-hidden="true"
                            style={
                              isSingleInRow
                                ? { width: '100%' }
                                : {
                                    flexGrow: spec.weight,
                                    flexShrink: 1,
                                    flexBasis: 0,
                                    minWidth: 0,
                                  }
                            }
                            className="sf-ghost-slot rounded-2xl min-h-[120px] flex items-center justify-center px-4 text-xs font-medium text-ink-success"
                          >
                            放置「{item.label}」到此位置
                          </div>
                        );
                      }

                      return (
                        <DashboardWidgetFrame
                          key={item.uid}
                          widget={item.widget}
                          index={item.sourceIndex}
                          totalCount={layout.activeWidgets.length}
                          profile={layout.activeProfile}
                          isEditing={layout.isEditing}
                          isDraggingThis={dragState?.uid === item.uid}
                          isAnyDragging={dragState !== null}
                          flexWeight={spec.weight}
                          isSingleInRow={isSingleInRow}
                          onStartDrag={startCanvasDrag}
                          onMoveStep={layout.moveWidgetStep}
                          onRemove={layout.removeWidget}
                          onChangeSize={layout.setWidgetSize}
                          onChangeVariant={layout.setWidgetVariant}
                        >
                          <DashboardWidgetRenderer widget={item.widget} data={dataBundle} />
                        </DashboardWidgetFrame>
                      );
                    })}
                  </div>
                );
              })
            )}
          </div>
        </div>

        {layout.isEditing && (
          <WidgetWarehouseRail
            railRef={warehouseRef}
            activeWidgets={layout.activeWidgets}
            isRemoveDropTarget={Boolean(
              dragState && dragState.source === 'canvas' && dragState.overWarehouse
            )}
            onAddWidget={(type) => layout.addWidget(type)}
            onStartWarehouseDrag={startWarehouseDrag}
          />
        )}
      </div>

      {dragState && (
        <div
          aria-hidden="true"
          style={{
            transform: `translate3d(${Math.round(dragState.x + 12)}px, ${Math.round(
              dragState.y + 12
            )}px, 0)`,
          }}
          className={`fixed top-0 left-0 z-50 pointer-events-none rounded-xl border px-3 py-2 text-xs font-medium shadow-popover flex items-center gap-2 ${
            dragState.source === 'canvas' && dragState.overWarehouse
              ? 'border-border-danger bg-surface-danger text-ink-danger'
              : 'border-border-strong bg-surface-card text-ink-primary'
          }`}
        >
          {dragState.source === 'canvas' && dragState.overWarehouse && (
            <Trash2 className="h-3.5 w-3.5 shrink-0" />
          )}
          <span>
            {dragState.source === 'canvas' && dragState.overWarehouse
              ? `松手移除「${dragState.label}」`
              : dragState.label}
          </span>
        </div>
      )}

      <FloatingActionDock visible={layout.isEditing && layout.isDirty} label="仪表盘布局未保存操作">
        <span className="text-ink-secondary font-medium px-1">仪表盘布局有未保存的改动</span>
        <button
          type="button"
          disabled={layout.saving}
          onClick={layout.discardAndExit}
          className={btnSecondaryCls}
        >
          <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
          <span>放弃修改</span>
        </button>
        <button
          type="button"
          disabled={layout.saving}
          aria-busy={layout.saving || undefined}
          onClick={() => void layout.saveAndExit()}
          className={btnPrimaryCls}
        >
          <Save className="h-3.5 w-3.5" aria-hidden="true" />
          <span>{layout.saving ? '保存中...' : '保存布局'}</span>
        </button>
      </FloatingActionDock>
    </div>
  );
}
