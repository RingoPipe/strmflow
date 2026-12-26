import type { ComponentProps } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowEdge, WorkflowNode, WorkflowNodeRun } from '../types/workflows';
import { WorkflowCanvas } from './WorkflowCanvas';

const SAMPLE_NODES: WorkflowNode[] = [
  {
    id: 'n1',
    kind: 'trigger_cron',
    label: '定时触发',
    x: 40,
    y: 80,
    config: { cron: '0 3 * * *' },
    on_error: 'stop',
  },
  {
    id: 'n2',
    kind: 'condition',
    label: '变更判断',
    x: 340,
    y: 80,
    config: { rule: 'prev_has_changes', threshold: 1 },
    on_error: 'stop',
  },
  {
    id: 'n3',
    kind: 'task_sync',
    label: '同步电影',
    x: 640,
    y: 40,
    config: { task_id: 'task-1', mode: 'full_tree', dry_run: false },
    on_error: 'stop',
  },
  {
    id: 'n4',
    kind: 'notify_message',
    label: '发送通知',
    x: 640,
    y: 200,
    config: { title: '完成', body: '已同步' },
    on_error: 'continue',
  },
];

const SAMPLE_EDGES: WorkflowEdge[] = [
  { id: 'e1', source: 'n1', source_port: 'out', target: 'n2' },
  { id: 'e2', source: 'n2', source_port: 'true', target: 'n3' },
];

type CanvasProps = ComponentProps<typeof WorkflowCanvas>;

function renderCanvas(overrides: Partial<CanvasProps> = {}) {
  const callbacks = {
    onSelectNode: vi.fn(),
    onSelectEdge: vi.fn(),
    onMoveNode: vi.fn(),
    onConnect: vi.fn(),
    onDeleteNode: vi.fn(),
    onDeleteEdge: vi.fn(),
    onAutoLayout: vi.fn(),
  };

  const utils = render(
    <WorkflowCanvas
      nodes={SAMPLE_NODES}
      edges={SAMPLE_EDGES}
      selectedNodeId={null}
      selectedEdgeId={null}
      nodeRunMap={{}}
      driveNameById={{ 'drv-1': 'Media Team Drive' }}
      taskNameById={{ 'task-1': 'Movies Sync' }}
      {...callbacks}
      {...overrides}
    />
  );

  return { ...utils, ...callbacks };
}

describe('WorkflowCanvas', () => {
  it('renders nodes, config summaries, run status badges, and accessible roles/labels', () => {
    const nodeRunMap: Record<string, WorkflowNodeRun> = {
      n1: {
        node_id: 'n1',
        label: '定时触发',
        kind: 'trigger_cron',
        status: 'success',
        duration_ms: 42,
        summary: '触发成功',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
      n3: {
        node_id: 'n3',
        label: '同步电影',
        kind: 'task_sync',
        status: 'failed',
        duration_ms: 150,
        summary: '网络超时',
        error: 'timeout',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
      n4: {
        node_id: 'n4',
        label: '发送通知',
        kind: 'notify_message',
        status: 'skipped',
        duration_ms: 0,
        summary: '条件未命中',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
    };

    renderCanvas({ selectedNodeId: 'n3', nodeRunMap });

    // Canvas landmark & polite live region
    const region = screen.getByRole('region', { name: '工作流画布' });
    expect(region).toBeInTheDocument();
    expect(region).toHaveAttribute('tabindex', '0');
    expect(screen.getByRole('status')).toHaveAttribute('aria-live', 'polite');
    expect(screen.getByRole('group', { name: '画布平移控制' })).toBeInTheDocument();

    // Node buttons with descriptive aria-labels and aria-pressed state
    const triggerNode = screen.getByRole('button', { name: /节点：定时触发，定时触发 \(Cron\)/ });
    const selectedNode = screen.getByRole('button', { name: /节点：同步电影，执行同步任务/ });
    expect(triggerNode).toHaveAttribute('aria-pressed', 'false');
    expect(selectedNode).toHaveAttribute('aria-pressed', 'true');

    // Trigger nodes do not render an input port; non-trigger nodes do
    expect(
      screen.queryByRole('button', { name: '连接到 定时触发 输入端口' })
    ).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '连接到 同步电影 输入端口' })).toBeInTheDocument();

    // Condition node renders both True and False output ports
    expect(
      screen.getByRole('button', { name: '从 变更判断 的 True 分支连线' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '从 变更判断 的 False 分支连线' })
    ).toBeInTheDocument();

    // Resolved task name summary and node run status badges
    expect(screen.getByText(/Movies Sync/)).toBeInTheDocument();
    expect(screen.getByText('42ms')).toBeInTheDocument();
    expect(screen.getByText('失败')).toBeInTheDocument();
    expect(screen.getByText('跳过')).toBeInTheDocument();

    // Unselected node cards use calibrated workflow node border tokens
    const triggerCard = triggerNode.closest('[role="group"]');
    expect(triggerCard).toBeInTheDocument();
    expect(triggerCard?.className).toContain('border-workflow-node-border');
    expect(triggerCard?.className).toContain('hover:border-workflow-node-border-hover');

    // Idle input ports render visibly with semantic indicator tokens instead of undefined bg-ink-faint
    const syncInPort = screen.getByRole('button', { name: '连接到 同步电影 输入端口' });
    const syncInPortDot = syncInPort.querySelector('span[aria-hidden="true"]');
    expect(syncInPortDot).toBeInTheDocument();
    expect(syncInPortDot?.className).toContain('bg-indicator-neutral');
    expect(syncInPortDot?.className).toContain('group-hover:bg-indicator-good');
    expect(syncInPortDot?.className).not.toContain('bg-ink-faint');

    // Skipped node cards use dashed border and subtle surface without dimming text via opacity-65
    const skippedCard = screen
      .getByRole('button', { name: /节点：发送通知/ })
      .closest('[role="group"]');
    expect(skippedCard).toBeInTheDocument();
    expect(skippedCard?.className).toContain('border-dashed');
    expect(skippedCard?.className).toContain('bg-surface-subtle');
    expect(skippedCard?.className).not.toContain('opacity-65');

    // Existing edges have accessible labels
    expect(
      screen.getByRole('button', { name: '连线：定时触发 到 变更判断，按 Delete 删除' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '连线：变更判断 (True 分支) 到 同步电影，按 Delete 删除' })
    ).toBeInTheDocument();
  });

  it('handles pointer and keyboard node selection and clears selection on background pointerdown', () => {
    const { onSelectNode, onSelectEdge } = renderCanvas();

    const syncNode = screen.getByRole('button', { name: /节点：同步电影/ });
    fireEvent.pointerDown(syncNode, { clientX: 120, clientY: 120 });
    expect(onSelectEdge).toHaveBeenCalledWith(null);
    expect(onSelectNode).toHaveBeenCalledWith('n3');

    onSelectNode.mockClear();
    onSelectEdge.mockClear();

    // Keyboard Enter and Space select the focused node
    const notifyNode = screen.getByRole('button', { name: /节点：发送通知/ });
    fireEvent.keyDown(notifyNode, { key: 'Enter' });
    expect(onSelectNode).toHaveBeenCalledWith('n4');
    expect(onSelectEdge).toHaveBeenCalledWith(null);

    onSelectNode.mockClear();
    fireEvent.keyDown(notifyNode, { key: ' ' });
    expect(onSelectNode).toHaveBeenCalledWith('n4');

    // Pointer down on canvas background clears both node and edge selection
    onSelectNode.mockClear();
    onSelectEdge.mockClear();
    const bgLayer = screen.getByTestId('workflow-canvas-transform');
    fireEvent.pointerDown(bgLayer, { clientX: 10, clientY: 10 });
    expect(onSelectNode).toHaveBeenCalledWith(null);
    expect(onSelectEdge).toHaveBeenCalledWith(null);
  });

  it('supports zoom, pan, fit-view, auto-layout toolbar controls and canvas keyboard shortcuts', async () => {
    const user = userEvent.setup();
    const { onAutoLayout } = renderCanvas();

    const region = screen.getByRole('region', { name: '工作流画布' });
    const transformLayer = screen.getByTestId('workflow-canvas-transform');

    expect(screen.getByText('100%')).toBeInTheDocument();
    expect(transformLayer.style.transform).toBe('translate(48px, 48px) scale(1)');

    // Toolbar zoom in / out
    await user.click(screen.getByRole('button', { name: '放大画布' }));
    expect(screen.getByText('110%')).toBeInTheDocument();
    expect(transformLayer.style.transform).toBe('translate(48px, 48px) scale(1.1)');

    await user.click(screen.getByRole('button', { name: '缩小画布' }));
    await user.click(screen.getByRole('button', { name: '缩小画布' }));
    expect(screen.getByText('90%')).toBeInTheDocument();

    // Toolbar pan controls (normal 40px step)
    await user.click(screen.getByRole('button', { name: '向上平移画布' }));
    expect(transformLayer.style.transform).toBe('translate(48px, 88px) scale(0.9)');
    await user.click(screen.getByRole('button', { name: '向左平移画布' }));
    expect(transformLayer.style.transform).toBe('translate(88px, 88px) scale(0.9)');
    await user.click(screen.getByRole('button', { name: '向下平移画布' }));
    expect(transformLayer.style.transform).toBe('translate(88px, 48px) scale(0.9)');
    await user.click(screen.getByRole('button', { name: '向右平移画布' }));
    expect(transformLayer.style.transform).toBe('translate(48px, 48px) scale(0.9)');

    // Canvas keyboard shortcuts: Arrow keys (with and without Shift) and +/- zoom
    fireEvent.keyDown(region, { key: 'ArrowRight' });
    expect(transformLayer.style.transform).toBe('translate(8px, 48px) scale(0.9)');
    fireEvent.keyDown(region, { key: 'ArrowLeft', shiftKey: true });
    expect(transformLayer.style.transform).toBe('translate(128px, 48px) scale(0.9)');
    fireEvent.keyDown(region, { key: '+' });
    expect(screen.getByText('100%')).toBeInTheDocument();
    fireEvent.keyDown(region, { key: '-' });
    expect(screen.getByText('90%')).toBeInTheDocument();

    // Mock viewport rect and trigger Fit View button and '0' shortcut
    vi.spyOn(region, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      left: 0,
      top: 0,
      right: 1000,
      bottom: 600,
      width: 1000,
      height: 600,
      toJSON: () => ({}),
    });

    await user.click(screen.getByRole('button', { name: '适配画布视野' }));
    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent(/已适配画布视野/);
    });

    // Auto-layout button invokes callback
    await user.click(screen.getByRole('button', { name: '自动排版' }));
    expect(onAutoLayout).toHaveBeenCalledTimes(1);
  });

  it('invokes node and edge deletion callbacks via pointer buttons and keyboard shortcuts', async () => {
    const user = userEvent.setup();
    const { onDeleteNode, onDeleteEdge, onMoveNode } = renderCanvas({ selectedEdgeId: 'e1' });

    // Pointer click on node delete button
    await user.click(screen.getByRole('button', { name: '删除节点 发送通知' }));
    expect(onDeleteNode).toHaveBeenCalledWith('n4');
    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent('已删除节点「发送通知」');
    });

    // Keyboard Delete and Backspace on focused node
    onDeleteNode.mockClear();
    const syncNode = screen.getByRole('button', { name: /节点：同步电影/ });
    fireEvent.keyDown(syncNode, { key: 'Delete' });
    expect(onDeleteNode).toHaveBeenCalledWith('n3');

    onDeleteNode.mockClear();
    fireEvent.keyDown(syncNode, { key: 'Backspace' });
    expect(onDeleteNode).toHaveBeenCalledWith('n3');

    // Keyboard nudging moves the node by 10px (or 50px with Shift)
    fireEvent.keyDown(syncNode, { key: 'ArrowRight' });
    expect(onMoveNode).toHaveBeenCalledWith('n3', 650, 40);
    fireEvent.keyDown(syncNode, { key: 'ArrowDown', shiftKey: true });
    expect(onMoveNode).toHaveBeenCalledWith('n3', 640, 90);

    // Pointer click on selected edge delete button
    await user.click(screen.getByRole('button', { name: '删除连线：定时触发 到 变更判断' }));
    expect(onDeleteEdge).toHaveBeenCalledWith('e1');

    // Keyboard Delete on edge element
    onDeleteEdge.mockClear();
    const edge2 = screen.getByRole('button', {
      name: '连线：变更判断 (True 分支) 到 同步电影，按 Delete 删除',
    });
    fireEvent.keyDown(edge2, { key: 'Delete' });
    expect(onDeleteEdge).toHaveBeenCalledWith('e2');
  });

  it('supports click-to-connect port wiring, Escape/button cancellation, duplicate guards, and pointer drag wiring', async () => {
    const user = userEvent.setup();
    const { onConnect } = renderCanvas();

    const condFalsePort = screen.getByRole('button', { name: '从 变更判断 的 False 分支连线' });
    const condTruePort = screen.getByRole('button', { name: '从 变更判断 的 True 分支连线' });
    const notifyInPort = screen.getByRole('button', { name: '连接到 发送通知 输入端口' });
    const syncInPort = screen.getByRole('button', { name: '连接到 同步电影 输入端口' });
    const condInPort = screen.getByRole('button', { name: '连接到 变更判断 输入端口' });

    // Start click-to-connect from False branch -> banner appears and port is aria-pressed="true"
    await user.click(condFalsePort);
    expect(condFalsePort).toHaveAttribute('aria-pressed', 'true');
    const pendingText = screen.getByText(/正在从「变更判断」 \(False 分支\)连线/);
    expect(pendingText).toBeInTheDocument();
    const bannerClassTokens = (pendingText.parentElement?.className ?? '').split(/\s+/);
    expect(bannerClassTokens).toContain('bottom-3');
    expect(bannerClassTokens).toContain('sm:bottom-auto');
    expect(bannerClassTokens).toContain('sm:top-14');

    // Self-connection is rejected
    await user.click(condInPort);
    expect(onConnect).not.toHaveBeenCalled();

    // Complete connection to notify node
    await user.click(notifyInPort);
    expect(onConnect).toHaveBeenCalledWith('n2', 'false', 'n4');
    expect(condFalsePort).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByText(/正在从「变更判断」/)).not.toBeInTheDocument();

    // Duplicate edge (n2 true -> n3 already exists in SAMPLE_EDGES) is blocked
    onConnect.mockClear();
    await user.click(condTruePort);
    await user.click(syncInPort);
    expect(onConnect).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent('该连线已存在');
    });

    // Cancel pending connection via Escape key
    const region = screen.getByRole('region', { name: '工作流画布' });
    fireEvent.keyDown(region, { key: 'Escape' });
    expect(condTruePort).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByText(/正在从「变更判断」/)).not.toBeInTheDocument();

    // Start pending connection and cancel via banner 取消 button
    await user.click(condFalsePort);
    expect(condFalsePort).toHaveAttribute('aria-pressed', 'true');
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(condFalsePort).toHaveAttribute('aria-pressed', 'false');

    // Pointer drag-to-connect from trigger output port to notify input port
    const triggerOutPort = screen.getByRole('button', { name: '从 定时触发 输出端口连线' });
    fireEvent(
      triggerOutPort,
      new MouseEvent('pointerdown', { bubbles: true, clientX: 200, clientY: 100 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 600, clientY: 220 }));
    fireEvent(
      notifyInPort,
      new MouseEvent('pointerup', { bubbles: true, clientX: 600, clientY: 220 })
    );
    expect(onConnect).toHaveBeenCalledWith('n1', 'out', 'n4');
  });

  it('prevents default and zooms canvas on Ctrl/Meta+Wheel while ignoring plain wheel events', () => {
    renderCanvas();
    const region = screen.getByRole('region', { name: '工作流画布' });
    vi.spyOn(region, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      left: 0,
      top: 0,
      right: 1000,
      bottom: 600,
      width: 1000,
      height: 600,
      toJSON: () => ({}),
    });

    const plainWheel = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      deltaY: -120,
      clientX: 300,
      clientY: 200,
    });
    fireEvent(region, plainWheel);
    expect(plainWheel.defaultPrevented).toBe(false);
    expect(screen.getByText('100%')).toBeInTheDocument();

    const ctrlWheel = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      ctrlKey: true,
      deltaY: -120,
      clientX: 300,
      clientY: 200,
    });
    fireEvent(region, ctrlWheel);
    expect(ctrlWheel.defaultPrevented).toBe(true);
    expect(screen.getByText('108%')).toBeInTheDocument();

    const metaWheel = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      metaKey: true,
      deltaY: 120,
      clientX: 300,
      clientY: 200,
    });
    fireEvent(region, metaWheel);
    expect(metaWheel.defaultPrevented).toBe(true);
    expect(screen.getByText('99%')).toBeInTheDocument();
  });

  it('handles empty canvas state safely across fit-view and auto-layout controls', async () => {
    const user = userEvent.setup();
    const { onAutoLayout } = renderCanvas({ nodes: [], edges: [] });

    expect(screen.getByRole('region', { name: '工作流画布' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /节点：/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '适配画布视野' }));
    await user.click(screen.getByRole('button', { name: '自动排版' }));
    expect(onAutoLayout).toHaveBeenCalledTimes(1);
  });

  it('hides the pending connection banner if the source node is removed while wiring', async () => {
    const user = userEvent.setup();
    const { rerender, ...callbacks } = renderCanvas();

    await user.click(screen.getByRole('button', { name: '从 变更判断 的 False 分支连线' }));
    const banner = screen.getByRole('region', { name: '连线模式提示' });
    expect(within(banner).getByText(/正在从「变更判断」/)).toBeInTheDocument();

    rerender(
      <WorkflowCanvas
        nodes={SAMPLE_NODES.filter((n) => n.id !== 'n2')}
        edges={[]}
        selectedNodeId={null}
        selectedEdgeId={null}
        nodeRunMap={{}}
        driveNameById={{ 'drv-1': 'Media Team Drive' }}
        taskNameById={{ 'task-1': 'Movies Sync' }}
        {...callbacks}
      />
    );

    expect(screen.queryByRole('region', { name: '连线模式提示' })).not.toBeInTheDocument();
  });

  it('supports background pointer drag panning and passes axe accessibility checks', async () => {
    const user = userEvent.setup();
    const { container } = renderCanvas({ selectedNodeId: 'n1', selectedEdgeId: 'e1' });

    const transformLayer = screen.getByTestId('workflow-canvas-transform');
    expect(transformLayer.style.transform).toBe('translate(48px, 48px) scale(1)');

    fireEvent(
      transformLayer,
      new MouseEvent('pointerdown', { bubbles: true, clientX: 100, clientY: 100 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 160, clientY: 145 }));
    fireEvent(window, new MouseEvent('pointerup', { bubbles: true, clientX: 160, clientY: 145 }));

    expect(transformLayer.style.transform).toBe('translate(108px, 93px) scale(1)');

    await user.click(screen.getByRole('button', { name: '从 变更判断 的 False 分支连线' }));
    const banner = screen.getByRole('region', { name: '连线模式提示' });
    expect(within(banner).getByText(/正在从「变更判断」/)).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('cancels active node drag on window blur without committing movement', () => {
    const { onMoveNode } = renderCanvas();
    const nodeGroup = screen.getByRole('group', { name: /定时触发/ });

    fireEvent(
      nodeGroup,
      new MouseEvent('pointerdown', { bubbles: true, button: 0, clientX: 40, clientY: 80 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 140, clientY: 160 }));
    fireEvent(window, new Event('blur'));
    fireEvent(window, new MouseEvent('pointerup', { bubbles: true, clientX: 140, clientY: 160 }));

    expect(onMoveNode).not.toHaveBeenCalled();
  });

  it('ignores non-primary mouse button clicks for background pan, node drag, and port wiring', () => {
    const { onSelectNode, onMoveNode } = renderCanvas();
    const transformLayer = screen.getByTestId('workflow-canvas-transform');
    const nodeGroup = screen.getByRole('group', { name: /定时触发/ });
    const outPort = screen.getByRole('button', { name: '从 定时触发 输出端口连线' });

    fireEvent(
      transformLayer,
      new MouseEvent('pointerdown', { bubbles: true, button: 2, clientX: 100, clientY: 100 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 200, clientY: 200 }));
    fireEvent(window, new MouseEvent('pointerup', { bubbles: true, clientX: 200, clientY: 200 }));
    expect(transformLayer.style.transform).toBe('translate(48px, 48px) scale(1)');

    fireEvent(
      nodeGroup,
      new MouseEvent('pointerdown', { bubbles: true, button: 2, clientX: 40, clientY: 80 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 120, clientY: 140 }));
    fireEvent(window, new MouseEvent('pointerup', { bubbles: true, clientX: 120, clientY: 140 }));
    expect(onSelectNode).not.toHaveBeenCalled();
    expect(onMoveNode).not.toHaveBeenCalled();

    fireEvent(
      outPort,
      new MouseEvent('pointerdown', { bubbles: true, button: 2, clientX: 260, clientY: 120 })
    );
    fireEvent(window, new MouseEvent('pointermove', { bubbles: true, clientX: 340, clientY: 120 }));
    expect(document.querySelector('path[stroke-dasharray="6 4"]')).toBeNull();
  });

  it('cancels pending live-region announcement frame on unmount', () => {
    const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame');
    try {
      const { unmount } = renderCanvas();
      fireEvent.click(screen.getByRole('button', { name: '放大画布' }));
      unmount();
      expect(cancelSpy).toHaveBeenCalled();
    } finally {
      cancelSpy.mockRestore();
    }
  });

  it('tracks edge focus, ignores stale edge blur, and clears focus when the focused edge is removed', () => {
    const { rerender, ...callbacks } = renderCanvas();

    const edge1 = screen.getByRole('button', {
      name: '连线：定时触发 到 变更判断，按 Delete 删除',
    });
    const edge2 = screen.getByRole('button', {
      name: '连线：变更判断 (True 分支) 到 同步电影，按 Delete 删除',
    });

    fireEvent.focus(edge1);
    expect(edge1.querySelector('path[stroke-width="4.5"]')).toBeInTheDocument();

    fireEvent.blur(edge1);
    expect(edge1.querySelector('path[stroke-width="4.5"]')).not.toBeInTheDocument();

    fireEvent.focus(edge1);
    fireEvent.focus(edge2);
    fireEvent.blur(edge1);
    expect(edge1.querySelector('path[stroke-width="4.5"]')).not.toBeInTheDocument();
    expect(edge2.querySelector('path[stroke-width="4.5"]')).toBeInTheDocument();

    rerender(
      <WorkflowCanvas
        nodes={SAMPLE_NODES}
        edges={SAMPLE_EDGES.filter((e) => e.id !== 'e2')}
        selectedNodeId={null}
        selectedEdgeId={null}
        nodeRunMap={{}}
        driveNameById={{ 'drv-1': 'Media Team Drive' }}
        taskNameById={{ 'task-1': 'Movies Sync' }}
        {...callbacks}
      />
    );
    expect(
      screen.queryByRole('button', {
        name: '连线：变更判断 (True 分支) 到 同步电影，按 Delete 删除',
      })
    ).not.toBeInTheDocument();

    rerender(
      <WorkflowCanvas
        nodes={SAMPLE_NODES}
        edges={SAMPLE_EDGES}
        selectedNodeId={null}
        selectedEdgeId={null}
        nodeRunMap={{}}
        driveNameById={{ 'drv-1': 'Media Team Drive' }}
        taskNameById={{ 'task-1': 'Movies Sync' }}
        {...callbacks}
      />
    );
    const restoredEdge2 = screen.getByRole('button', {
      name: '连线：变更判断 (True 分支) 到 同步电影，按 Delete 删除',
    });
    expect(restoredEdge2.querySelector('path[stroke-width="4.5"]')).not.toBeInTheDocument();
  });
});
