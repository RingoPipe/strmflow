import type { KeyboardEvent } from 'react';

export interface CanvasKeyboardNavigationHandlers {
  hasPendingConnection: boolean;
  onCancelPendingConnection: () => void;
  onPanBy: (dx: number, dy: number, directionLabel: string) => void;
  onZoomBy: (delta: number) => void;
  onFitView: () => void;
}

export function handleCanvasKeyDownEvent(
  e: KeyboardEvent<HTMLDivElement>,
  handlers: CanvasKeyboardNavigationHandlers
): void {
  if (e.key === 'Escape' && handlers.hasPendingConnection) {
    e.preventDefault();
    e.stopPropagation();
    handlers.onCancelPendingConnection();
    return;
  }
  if (e.target !== e.currentTarget) return;

  const step = e.shiftKey ? 120 : 40;
  if (e.key === 'ArrowUp') {
    e.preventDefault();
    handlers.onPanBy(0, step, '向上平移画布');
  } else if (e.key === 'ArrowDown') {
    e.preventDefault();
    handlers.onPanBy(0, -step, '向下平移画布');
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault();
    handlers.onPanBy(step, 0, '向左平移画布');
  } else if (e.key === 'ArrowRight') {
    e.preventDefault();
    handlers.onPanBy(-step, 0, '向右平移画布');
  } else if (e.key === '+' || e.key === '=') {
    e.preventDefault();
    handlers.onZoomBy(0.1);
  } else if (e.key === '-' || e.key === '_') {
    e.preventDefault();
    handlers.onZoomBy(-0.1);
  } else if (e.key === '0') {
    e.preventDefault();
    handlers.onFitView();
  }
}
