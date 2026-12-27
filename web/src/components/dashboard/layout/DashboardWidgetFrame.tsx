import type React from 'react';
import { ArrowLeft, ArrowRight, GripVertical, X } from 'lucide-react';
import type {
  DashboardDeviceProfile,
  DashboardWidgetInstance,
  DashboardWidgetSize,
  DashboardWidgetType,
} from '../../../types/dashboardLayout';
import { getWidgetMeta, WIDGET_SIZE_SPECS } from './widgetRegistry';

export interface DashboardWidgetFrameProps {
  widget: DashboardWidgetInstance;
  index: number;
  totalCount: number;
  profile: DashboardDeviceProfile;
  isEditing: boolean;
  isDraggingThis: boolean;
  isAnyDragging: boolean;
  flexWeight: number;
  isSingleInRow: boolean;
  onStartDrag: (
    event: React.PointerEvent<HTMLElement>,
    uid: string,
    type: DashboardWidgetType,
    size: DashboardWidgetSize
  ) => void;
  onMoveStep: (uid: string, delta: -1 | 1) => void;
  onRemove: (uid: string) => void;
  onChangeSize: (uid: string, size: DashboardWidgetSize) => void;
  onChangeVariant: (uid: string, variant: string) => void;
  children: React.ReactNode;
}

export function DashboardWidgetFrame({
  widget,
  index,
  totalCount,
  profile,
  isEditing,
  isDraggingThis,
  isAnyDragging,
  flexWeight,
  isSingleInRow,
  onStartDrag,
  onMoveStep,
  onRemove,
  onChangeSize,
  onChangeVariant,
  children,
}: DashboardWidgetFrameProps) {
  const meta = getWidgetMeta(widget.type);
  const style: React.CSSProperties = isSingleInRow
    ? { width: '100%' }
    : { flexGrow: flexWeight, flexShrink: 1, flexBasis: 0, minWidth: 0 };

  if (!isEditing) {
    return (
      <div data-widget-uid={widget.uid} className="sf-cq-card min-w-0" style={style}>
        {children}
      </div>
    );
  }

  return (
    <div
      data-widget-uid={widget.uid}
      style={style}
      className={`sf-cq-card sf-widget-edit-shell min-w-0 rounded-[22px] border border-dashed p-1.5 transition-[opacity,border-color] duration-150 flex flex-col gap-1.5 ${
        isDraggingThis
          ? 'opacity-40 border-ink-success'
          : 'border-border-strong bg-surface-subtle/35'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-1.5 px-1 pt-0.5">
        <button
          type="button"
          onPointerDown={(e) => onStartDrag(e, widget.uid, widget.type, widget.size)}
          aria-label={`拖拽排序 ${meta.name}`}
          className="inline-flex items-center gap-1.5 h-7 max-lg:h-10 rounded-lg px-2 text-xs leading-none font-medium text-ink-primary hover:bg-surface-card cursor-grab active:cursor-grabbing touch-none transition-colors"
        >
          <GripVertical className="h-3.5 w-3.5 text-ink-muted shrink-0" aria-hidden="true" />
          <span className="truncate">{meta.name}</span>
        </button>

        <div className="flex flex-wrap items-center gap-1.5">
          {meta.variants.length > 1 && (
            <div
              role="group"
              aria-label={`${meta.name}展示风格`}
              className="inline-flex items-center h-7 max-lg:h-10 rounded-lg border border-border-default bg-surface-card p-[2px]"
            >
              {meta.variants.map((v) => {
                const active = widget.variant === v.id;
                return (
                  <button
                    key={v.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => onChangeVariant(widget.uid, v.id)}
                    className={`inline-flex items-center justify-center h-full rounded-[6px] px-2 text-[11px] leading-none font-medium transition-colors whitespace-nowrap ${
                      active
                        ? 'sf-btn-primary'
                        : 'text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle'
                    }`}
                  >
                    {v.label}
                  </button>
                );
              })}
            </div>
          )}

          {profile === 'desktop' && meta.allowedSizes.length > 1 && (
            <div
              role="group"
              aria-label={`${meta.name}弹性尺寸`}
              className="inline-flex items-center h-7 max-lg:h-10 rounded-lg border border-border-default bg-surface-card p-[2px]"
            >
              {meta.allowedSizes.map((sz) => {
                const active = widget.size === sz;
                return (
                  <button
                    key={sz}
                    type="button"
                    aria-pressed={active}
                    onClick={() => onChangeSize(widget.uid, sz)}
                    className={`inline-flex items-center justify-center h-full rounded-[6px] px-2 text-[11px] leading-none font-medium transition-colors ${
                      active
                        ? 'bg-ink-primary text-surface-card'
                        : 'text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle'
                    }`}
                  >
                    {WIDGET_SIZE_SPECS[sz].label}
                  </button>
                );
              })}
            </div>
          )}

          <div className="inline-flex items-center gap-1">
            <button
              type="button"
              disabled={index <= 0}
              onClick={() => onMoveStep(widget.uid, -1)}
              aria-label={`前移 ${meta.name}`}
              title="前移"
              className="inline-flex h-7 w-7 max-lg:h-10 max-lg:w-10 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle disabled:opacity-35 transition-colors"
            >
              <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              disabled={index >= totalCount - 1}
              onClick={() => onMoveStep(widget.uid, 1)}
              aria-label={`后移 ${meta.name}`}
              title="后移"
              className="inline-flex h-7 w-7 max-lg:h-10 max-lg:w-10 items-center justify-center rounded-lg border border-control-border bg-surface-card text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle disabled:opacity-35 transition-colors"
            >
              <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              onClick={() => onRemove(widget.uid)}
              aria-label={`移除组件 ${meta.name}`}
              title="移除组件"
              className="inline-flex h-7 w-7 max-lg:h-10 max-lg:w-10 items-center justify-center rounded-lg border border-border-danger bg-surface-danger text-ink-danger hover:bg-surface-danger-hover transition-colors"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>
      </div>

      <div
        key={widget.variant}
        className={`flex-1 flex flex-col sf-panel-enter ${
          isAnyDragging ? 'pointer-events-none select-none' : ''
        }`}
      >
        {children}
      </div>
    </div>
  );
}
