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
      onPointerDown={(e) => e.stopPropagation()}
      className="absolute top-3 right-3 z-20 flex items-center gap-1 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white/95 dark:bg-zinc-900/95 px-1.5 py-1 shadow-sm text-xs backdrop-blur-sm"
    >
      <button
        type="button"
        title="缩小"
        aria-label="缩小画布"
        onClick={() => onZoomBy(-0.1)}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <ZoomOut className="h-3.5 w-3.5" />
      </button>
      <span className="font-mono text-[11px] w-10 text-center text-slate-600 dark:text-zinc-300">
        {Math.round(zoom * 100)}%
      </span>
      <button
        type="button"
        title="放大"
        aria-label="放大画布"
        onClick={() => onZoomBy(0.1)}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <ZoomIn className="h-3.5 w-3.5" />
      </button>
      <span className="h-3.5 w-px bg-slate-200 dark:bg-zinc-700 mx-0.5" />
      <button
        type="button"
        title="适配画布视野"
        aria-label="适配画布视野"
        onClick={onFitView}
        className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <Maximize2 className="h-3.5 w-3.5" />
      </button>
      <button
        type="button"
        title="自动排版"
        aria-label="自动排版"
        onClick={onAutoLayout}
        className="inline-flex items-center gap-1 h-7 min-h-6 px-2 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <LayoutGrid className="h-3.5 w-3.5" />
        <span>排版</span>
      </button>
      <span className="h-3.5 w-px bg-slate-200 dark:bg-zinc-700 mx-0.5" />
      <div className="flex items-center gap-1" role="group" aria-label="画布平移控制">
        <button
          type="button"
          title="向上平移画布"
          aria-label="向上平移画布"
          onClick={(e) => onPanBy(0, e.shiftKey ? 120 : 40, '向上平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
        >
          <ChevronUp className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          title="向下平移画布"
          aria-label="向下平移画布"
          onClick={(e) => onPanBy(0, -(e.shiftKey ? 120 : 40), '向下平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
        >
          <ChevronDown className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          title="向左平移画布"
          aria-label="向左平移画布"
          onClick={(e) => onPanBy(e.shiftKey ? 120 : 40, 0, '向左平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
        >
          <ChevronLeft className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          title="向右平移画布"
          aria-label="向右平移画布"
          onClick={(e) => onPanBy(-(e.shiftKey ? 120 : 40), 0, '向右平移画布')}
          className="inline-flex items-center justify-center h-7 w-7 min-h-6 min-w-6 rounded hover:bg-slate-100 dark:hover:bg-zinc-800 text-slate-600 dark:text-zinc-300 focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
        >
          <ChevronRight className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
});
