import { fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import { CanvasEdgesLayer } from './CanvasEdgesLayer';
import type { WiringState } from './useCanvasViewport';

const NODES: Record<string, WorkflowNode> = {
  n1: {
    id: 'n1',
    kind: 'trigger_manual',
    label: '触发器',
    x: 40,
    y: 100,
    config: {},
    on_error: 'stop',
  },
  n2: {
    id: 'n2',
    kind: 'condition',
    label: '条件判断',
    x: 360,
    y: 100,
    config: { rule: 'prev_has_changes' },
    on_error: 'stop',
  },
  n3: {
    id: 'n3',
    kind: 'notify_message',
    label: '成功通知',
    x: 680,
    y: 40,
    config: {},
    on_error: 'stop',
  },
  n4: {
    id: 'n4',
    kind: 'delay',
    label: '延时重试',
    x: 680,
    y: 180,
    config: { seconds: 5 },
    on_error: 'stop',
  },
};

const EDGES: WorkflowEdge[] = [
  { id: 'e-out', source: 'n1', source_port: 'out', target: 'n2' },
  { id: 'e-true', source: 'n2', source_port: 'true', target: 'n3' },
  { id: 'e-false', source: 'n2', source_port: 'false', target: 'n4' },
  { id: 'e-orphan', source: 'n1', source_port: 'out', target: 'missing-node' },
];

describe('CanvasEdgesLayer', () => {
  it('renders bezier paths with port-specific strokes/markers, skips orphan edges, and supports selection & deletion', () => {
    const edgeRefs = { current: {} as Record<string, SVGGElement | null> };
    const onSelectNode = vi.fn();
    const onSelectEdge = vi.fn();
    const onFocusEdge = vi.fn();
    const onDeleteEdge = vi.fn();
    const announce = vi.fn();

    const { container } = render(
      <CanvasEdgesLayer
        edges={EDGES}
        nodeById={NODES}
        selectedEdgeId="e-true"
        focusedEdgeId={null}
        wiring={null}
        edgeRefs={edgeRefs}
        onSelectNode={onSelectNode}
        onSelectEdge={onSelectEdge}
        onFocusEdge={onFocusEdge}
        onDeleteEdge={onDeleteEdge}
        announce={announce}
      />
    );

    // Orphan edge skipped -> only 3 edge groups rendered
    const outEdge = screen.getByRole('button', {
      name: '连线：触发器 到 条件判断，按 Delete 删除',
    });
    const trueEdge = screen.getByRole('button', {
      name: '连线：条件判断 (True 分支) 到 成功通知，按 Delete 删除',
    });
    const falseEdge = screen.getByRole('button', {
      name: '连线：条件判断 (False 分支) 到 延时重试，按 Delete 删除',
    });

    expect(outEdge).toHaveAttribute('aria-pressed', 'false');
    expect(trueEdge).toHaveAttribute('aria-pressed', 'true');
    expect(falseEdge).toHaveAttribute('aria-pressed', 'false');

    // Out edge uses slate stroke, selected true edge uses opaque high-contrast focus stroke, false edge uses amber + dash pattern
    const outPath = outEdge.querySelector('path[marker-end="url(#wf-arrow-slate)"]');
    expect(outPath).toBeInTheDocument();
    expect(outPath).not.toHaveAttribute('stroke-dasharray');

    const truePath = trueEdge.querySelector('path[marker-end="url(#wf-arrow-blue)"]');
    expect(truePath).toBeInTheDocument();
    expect(truePath).not.toHaveAttribute('stroke-dasharray');

    const highlightPath = trueEdge.querySelector('path[stroke-width="4.5"]');
    expect(highlightPath).toBeInTheDocument();
    expect(highlightPath).toHaveAttribute('stroke', 'var(--focus-ring-color)');
    expect(highlightPath).not.toHaveAttribute('stroke-opacity');

    const falsePath = falseEdge.querySelector('path[marker-end="url(#wf-arrow-amber)"]');
    expect(falsePath).toBeInTheDocument();
    expect(falsePath).toHaveAttribute('stroke', 'var(--edge-false)');
    expect(falsePath).toHaveAttribute('stroke-dasharray', '5 3');

    // Verify SVG defs markers exist
    expect(container.querySelector('#wf-arrow-green')).toBeInTheDocument();

    // Keyboard select and delete on edge group
    fireEvent.focus(outEdge);
    expect(onFocusEdge).toHaveBeenCalledWith('e-out');

    fireEvent.blur(outEdge);
    expect(onFocusEdge).toHaveBeenLastCalledWith(null);

    const outHitPath = outEdge.querySelector('path[stroke="transparent"]');
    expect(outHitPath).toBeInTheDocument();
    if (outHitPath) {
      fireEvent.click(outHitPath);
    }
    expect(onSelectNode).toHaveBeenCalledWith(null);
    expect(onSelectEdge).toHaveBeenCalledWith('e-out');

    fireEvent.keyDown(outEdge, { key: 'Enter' });
    expect(onSelectNode).toHaveBeenCalledWith(null);
    expect(onSelectEdge).toHaveBeenCalledWith('e-out');
    expect(announce).toHaveBeenCalledWith('已选中连线：触发器 到 条件判断');

    fireEvent.keyDown(falseEdge, { key: 'Delete' });
    expect(onDeleteEdge).toHaveBeenCalledWith('e-false');

    // Midpoint floating delete button for selected edge e-true
    const deleteBtn = screen.getByRole('button', { name: '删除连线：条件判断 到 成功通知' });
    fireEvent.click(deleteBtn);
    expect(onDeleteEdge).toHaveBeenCalledWith('e-true');
  });

  it('renders dashed live wiring preview path only when wiring.hasDragged is true', () => {
    const baseWiring: WiringState = {
      sourceId: 'n2',
      sourcePort: 'true',
      startClientX: 500,
      startClientY: 120,
      startX: 588,
      startY: 122.8,
      curX: 720,
      curY: 180,
      hasDragged: false,
    };

    const { container, rerender } = render(
      <CanvasEdgesLayer
        edges={[]}
        nodeById={NODES}
        selectedEdgeId={null}
        focusedEdgeId={null}
        wiring={baseWiring}
        edgeRefs={{ current: {} }}
        onSelectNode={vi.fn()}
        onSelectEdge={vi.fn()}
        onFocusEdge={vi.fn()}
        onDeleteEdge={vi.fn()}
        announce={vi.fn()}
      />
    );

    expect(container.querySelector('path[stroke-dasharray="6 4"]')).not.toBeInTheDocument();

    rerender(
      <CanvasEdgesLayer
        edges={[]}
        nodeById={NODES}
        selectedEdgeId={null}
        focusedEdgeId={null}
        wiring={{ ...baseWiring, hasDragged: true }}
        edgeRefs={{ current: {} }}
        onSelectNode={vi.fn()}
        onSelectEdge={vi.fn()}
        onFocusEdge={vi.fn()}
        onDeleteEdge={vi.fn()}
        announce={vi.fn()}
      />
    );

    const dashedPath = container.querySelector('path[stroke-dasharray="6 4"]');
    expect(dashedPath).toBeInTheDocument();
    expect(dashedPath).toHaveAttribute('stroke', 'var(--edge-true)');
    expect(dashedPath?.getAttribute('d')).toMatch(/^M 588 122\.8 C /);
  });

  it('inverse-scales edge hit strokeWidth and selected-edge delete button across zoom levels with zero axe violations', async () => {
    const baseProps = {
      edges: EDGES,
      nodeById: NODES,
      selectedEdgeId: 'e-true',
      focusedEdgeId: null,
      wiring: null,
      edgeRefs: { current: {} as Record<string, SVGGElement | null> },
      onSelectNode: vi.fn(),
      onSelectEdge: vi.fn(),
      onFocusEdge: vi.fn(),
      onDeleteEdge: vi.fn(),
      announce: vi.fn(),
    };

    const { container, rerender } = render(<CanvasEdgesLayer {...baseProps} zoom={1} />);

    const getHitPaths = () => Array.from(container.querySelectorAll('path[stroke="transparent"]'));
    expect(getHitPaths()).toHaveLength(3);
    for (const path of getHitPaths()) {
      expect(path).toHaveAttribute('stroke-width', '24');
    }

    const deleteBtn = screen.getByRole('button', { name: '删除连线：条件判断 到 成功通知' });
    expect(deleteBtn.style.minWidth).toBe('max(24px, calc(24px / var(--canvas-zoom, 1)))');
    expect(deleteBtn.style.minHeight).toBe('max(24px, calc(24px / var(--canvas-zoom, 1)))');
    expect(deleteBtn.className.split(/\s+/)).toContain('z-10');
    const visualCircle = deleteBtn.querySelector('span[aria-hidden="true"]');
    expect(visualCircle).toBeInTheDocument();
    expect(visualCircle?.className).toContain('h-6');
    expect(visualCircle?.className).toContain('w-6');

    rerender(<CanvasEdgesLayer {...baseProps} zoom={1.6} />);
    for (const path of getHitPaths()) {
      expect(path).toHaveAttribute('stroke-width', '24');
    }

    rerender(<CanvasEdgesLayer {...baseProps} zoom={0.5} />);
    for (const path of getHitPaths()) {
      expect(path).toHaveAttribute('stroke-width', '48');
    }

    rerender(<CanvasEdgesLayer {...baseProps} zoom={0.45} />);
    for (const path of getHitPaths()) {
      expect(path).toHaveAttribute('stroke-width', '54');
    }

    rerender(<CanvasEdgesLayer {...baseProps} zoom={0} />);
    for (const path of getHitPaths()) {
      expect(path).toHaveAttribute('stroke-width', '24');
    }

    const results = await axe.run(container, {
      rules: {
        'color-contrast': { enabled: false },
      },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders false and default wiring preview strokes, stops pointerDown on delete button, and cleans edgeRefs on unmount', () => {
    const edgeRefs = { current: {} as Record<string, SVGGElement | null> };
    const parentPointerDown = vi.fn();
    const baseWiring: WiringState = {
      sourceId: 'n2',
      sourcePort: 'false',
      startClientX: 500,
      startClientY: 120,
      startX: 588,
      startY: 150,
      curX: 720,
      curY: 180,
      hasDragged: true,
    };

    const { container, rerender, unmount } = render(
      <div onPointerDown={parentPointerDown}>
        <CanvasEdgesLayer
          edges={EDGES}
          nodeById={NODES}
          selectedEdgeId="e-true"
          focusedEdgeId="e-out"
          wiring={baseWiring}
          edgeRefs={edgeRefs}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onFocusEdge={vi.fn()}
          onDeleteEdge={vi.fn()}
          announce={vi.fn()}
        />
      </div>
    );

    expect(edgeRefs.current['e-out']).toBeInstanceOf(SVGGElement);
    expect(container.querySelector('path[stroke-dasharray="6 4"]')).toHaveAttribute(
      'stroke',
      'var(--edge-false)'
    );

    const deleteBtn = screen.getByRole('button', { name: '删除连线：条件判断 到 成功通知' });
    fireEvent.pointerDown(deleteBtn);
    expect(parentPointerDown).not.toHaveBeenCalled();

    rerender(
      <div onPointerDown={parentPointerDown}>
        <CanvasEdgesLayer
          edges={EDGES}
          nodeById={NODES}
          selectedEdgeId={null}
          focusedEdgeId={null}
          wiring={{ ...baseWiring, sourcePort: 'out' }}
          edgeRefs={edgeRefs}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onFocusEdge={vi.fn()}
          onDeleteEdge={vi.fn()}
          announce={vi.fn()}
        />
      </div>
    );
    expect(container.querySelector('path[stroke-dasharray="6 4"]')).toHaveAttribute(
      'stroke',
      'var(--edge-active)'
    );

    unmount();
    expect(Object.keys(edgeRefs.current)).toHaveLength(0);
  });
});
