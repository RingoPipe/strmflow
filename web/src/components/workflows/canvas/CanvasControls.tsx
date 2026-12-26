import React from 'react';
import {
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  LayoutGrid,
  Maximize2,
  ZoomIn,
  ZoomOut,
} from 'lucide-react';

export const CanvasControls = React.memo(function CanvasControls({
  zoom,
  onZoomBy,
  onFitView,
  onAutoLayout,
  onPanBy,
}: {
  zoom: number;
  onZoomBy: (delta: number) => void;
  onFitView: () => void;
  onAutoLayout: () => void;
  onPanBy: (dx: number, dy: number, directionLabel: string) => void;
}) {
  return (
    <div
      role="toolbar"
      aria-label="画布视图控制"
      onPointerDown={(e) => e.stopPropagation()}
      className="absolute top-3 right-3 z-20 max-w-[calc(100%-1.5rem)] flex flex-wrap items-center justify-end gap-1 rounded-lg border border-border-default bg-surface-elevated/95 px-1.5 py-1 shadow-sm text-xs backdrop-blur-sm"
    >
      <button
        type="button"
        title="缩小"
        aria-label="缩小画布"
        onClick={() => onZoomBy(-0.1)}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
      >
        <ZoomOut className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <span className="font-mono tabular-nums text-[11px] w-10 text-center text-ink-secondary">
        {Math.round(zoom * 100)}%
      </span>
      <button
        type="button"
        title="放大"
        aria-label="放大画布"
        onClick={() => onZoomBy(0.1)}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
      >
        <ZoomIn className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <span aria-hidden="true" className="h-3.5 w-px bg-border-default mx-0.5" />
      <button
        type="button"
        title="适配画布视野"
        aria-label="适配画布视野"
        onClick={onFitView}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
      >
        <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
      <button
        type="button"
        title="自动排版"
        aria-label="自动排版"
        onClick={onAutoLayout}
        className="inline-flex items-center gap-1 h-7 min-h-6 px-2 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
      >
        <LayoutGrid className="h-3.5 w-3.5" aria-hidden="true" />
        <span>排版</span>
      </button>
      <span
        aria-hidden="true"
        className="hidden sm:inline-block h-3.5 w-px bg-border-default mx-0.5"
      />
      <div className="flex items-center gap-1" role="group" aria-label="画布平移控制">
        <button
          type="button"
          title="向上平移画布"
          aria-label="向上平移画布"
          onClick={(e) => onPanBy(0, e.shiftKey ? 120 : 40, '向上平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
        >
          <ChevronUp className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          title="向下平移画布"
          aria-label="向下平移画布"
          onClick={(e) => onPanBy(0, -(e.shiftKey ? 120 : 40), '向下平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
        >
          <ChevronDown className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          title="向左平移画布"
          aria-label="向左平移画布"
          onClick={(e) => onPanBy(e.shiftKey ? 120 : 40, 0, '向左平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
        >
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
        <button
          type="button"
          title="向右平移画布"
          aria-label="向右平移画布"
          onClick={(e) => onPanBy(-(e.shiftKey ? 120 : 40), 0, '向右平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-surface-subtle text-ink-secondary hover:text-ink-primary"
        >
          <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>
  );
});
