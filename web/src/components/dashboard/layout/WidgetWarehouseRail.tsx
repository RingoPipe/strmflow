import type React from 'react';
import { Check, GripVertical, Plus, Trash2 } from 'lucide-react';
import type { DashboardWidgetInstance, DashboardWidgetType } from '../../../types/dashboardLayout';
import { WidgetMiniPreview } from './WidgetMiniPreview';
import {
  ALL_WIDGET_TYPES,
  DASHBOARD_WIDGET_REGISTRY,
  WIDGET_GROUP_LABELS,
  WIDGET_GROUP_ORDER,
} from './widgetRegistry';

export interface WidgetWarehouseRailProps {
  railRef: React.RefObject<HTMLElement>;
  activeWidgets: readonly DashboardWidgetInstance[];
  isRemoveDropTarget: boolean;
  onAddWidget: (type: DashboardWidgetType) => void;
  onStartWarehouseDrag: (event: React.PointerEvent<HTMLElement>, type: DashboardWidgetType) => void;
}

export function WidgetWarehouseRail({
  railRef,
  activeWidgets,
  isRemoveDropTarget,
  onAddWidget,
  onStartWarehouseDrag,
}: WidgetWarehouseRailProps) {
  const placedTypes = new Set(activeWidgets.map((w) => w.type));

  return (
    <aside
      ref={railRef}
      aria-label="组件仓库"
      className={`w-full lg:w-[304px] shrink-0 rounded-2xl border transition-colors ${
        isRemoveDropTarget
          ? 'border-border-danger bg-surface-danger/60'
          : 'border-border-default surface-card'
      }`}
    >
      <div className="px-4 py-3 border-b border-border-subtle flex items-center justify-between gap-2">
        <div>
          <h2 className="text-[13px] font-semibold text-ink-primary">组件仓库</h2>
          <p className="text-[11px] text-ink-muted mt-0.5">拖入画布排布，或点击按钮添加</p>
        </div>
        <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
          {placedTypes.size}/{ALL_WIDGET_TYPES.length}
        </span>
      </div>

      {isRemoveDropTarget && (
        <div className="mx-3 mt-3 rounded-xl border border-dashed border-border-danger bg-surface-card/90 px-3 py-2.5 flex items-center justify-center gap-2 text-xs font-medium text-ink-danger">
          <Trash2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>松手即可移出当前画布</span>
        </div>
      )}

      <div className="p-3 space-y-4 lg:max-h-[calc(100vh-190px)] lg:overflow-y-auto sf-no-scrollbar">
        {WIDGET_GROUP_ORDER.map((group) => {
          const groupWidgets = ALL_WIDGET_TYPES.map((t) => DASHBOARD_WIDGET_REGISTRY[t]).filter(
            (meta) => meta.group === group
          );

          return (
            <div key={group} className="space-y-2">
              <div className="px-1 text-[11px] font-semibold uppercase tracking-wider text-ink-muted">
                {WIDGET_GROUP_LABELS[group]}
              </div>
              <div className="space-y-2">
                {groupWidgets.map((meta) => {
                  const isPlaced = placedTypes.has(meta.type);
                  return (
                    <div
                      key={meta.type}
                      onPointerDown={
                        isPlaced ? undefined : (e) => onStartWarehouseDrag(e, meta.type)
                      }
                      className={`rounded-xl border p-2.5 transition-colors ${
                        isPlaced
                          ? 'border-border-subtle bg-surface-subtle/40 opacity-75'
                          : 'border-border-default bg-surface-card hover:border-border-strong cursor-grab active:cursor-grabbing touch-none'
                      }`}
                    >
                      <WidgetMiniPreview type={meta.type} />
                      <div className="mt-2 flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex items-center gap-1 text-xs font-medium text-ink-primary">
                            {!isPlaced && (
                              <GripVertical
                                className="h-3 w-3 shrink-0 text-ink-muted"
                                aria-hidden="true"
                              />
                            )}
                            <span className="truncate">{meta.name}</span>
                          </div>
                          <p className="mt-0.5 text-[11px] leading-snug text-ink-muted line-clamp-2">
                            {meta.description}
                          </p>
                        </div>

                        {isPlaced ? (
                          <span className="shrink-0 inline-flex items-center justify-center gap-1 h-7 rounded-lg bg-surface-subtle px-2 text-[11px] leading-none font-medium text-ink-muted">
                            <Check
                              className="h-3 w-3 shrink-0 text-ink-success"
                              aria-hidden="true"
                            />
                            <span>已添加</span>
                          </span>
                        ) : (
                          <button
                            type="button"
                            onPointerDown={(e) => e.stopPropagation()}
                            onClick={() => onAddWidget(meta.type)}
                            aria-label={`添加组件 ${meta.name}`}
                            className="shrink-0 inline-flex items-center justify-center gap-1 h-7 max-lg:h-11 rounded-lg border border-control-border bg-surface-card hover:bg-surface-subtle hover:border-control-border-hover px-2.5 max-lg:px-3 text-[11.5px] leading-none font-medium text-ink-primary transition-colors"
                          >
                            <Plus className="h-3 w-3 shrink-0" aria-hidden="true" />
                            <span>添加</span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>
    </aside>
  );
}
