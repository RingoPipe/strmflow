import { fireEvent, render, renderHook, screen } from '@testing-library/react';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowNode, WorkflowNodeRun } from '../../../types/workflows';
import { CanvasNodeCard } from './CanvasNodeCard';
import { WorkflowCanvasProvider } from './WorkflowCanvasProvider';
import { useWorkflowCanvasContext, type WorkflowCanvasContextValue } from './workflowCanvasContext';
import { NODE_H, NODE_W } from './nodeCatalog';

type CardTestProps = React.ComponentProps<typeof CanvasNodeCard> & WorkflowCanvasContextValue;

function makeCardProps(overrides: Partial<CardTestProps> = {}): CardTestProps {
  const node: WorkflowNode = {
    id: 'n-task',
    kind: 'task_sync',
    label: '同步电影',
    x: 200,
    y: 120,
    config: { task_id: 't1', mode: 'full_tree', dry_run: false },
    on_error: 'stop',
  };
  return {
    node,
    isSelected: false,
    run: undefined,
    driveNameById: { d1: '主网盘' },
    taskNameById: { t1: '电影库同步' },
    pendingConnection: null,
    activeWire: null,
    suppressNextPortClickRef: { current: false },
    nodeRef: vi.fn(),
    onSelectNode: vi.fn(),
    onSelectEdge: vi.fn(),
    onStartDrag: vi.fn(),
    onMoveNode: vi.fn(),
    onDeleteNode: vi.fn(),
    onStartWiring: vi.fn(),
    onClearWiring: vi.fn(),
    onTogglePendingConnection: vi.fn(),
    onCompleteConnection: vi.fn(() => true),
    announce: vi.fn(),
    ...overrides,
  };
}

function renderCardElement(props: CardTestProps) {
  const { node, isSelected, run, ...ctx } = props;
  return (
    <WorkflowCanvasProvider value={ctx}>
      <CanvasNodeCard node={node} isSelected={isSelected} run={run} />
    </WorkflowCanvasProvider>
  );
}

describe('CanvasNodeCard', () => {
  it('renders ARIA group, sibling selection button, dimensions, config summary, target-size ports, and keyboard controls with zero axe violations', async () => {
    const props = makeCardProps({
      isSelected: true,
      run: {
        node_id: 'n-task',
        kind: 'task_sync',
        label: '同步电影',
        status: 'success',
        duration_ms: 320,
        summary: 'OK',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
    });

    const { container } = render(renderCardElement(props));

    const group = screen.getByRole('group', {
      name: '节点：同步电影，执行同步任务，坐标 (200, 120)',
    });
    expect(group.style.width).toBe(`${NODE_W}px`);
    expect(group.style.height).toBe(`${NODE_H}px`);

    const card = screen.getByRole('button', {
      name: '节点：同步电影，执行同步任务，坐标 (200, 120)',
    });
    expect(card).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText('电影库同步 · 树同步')).toBeInTheDocument();
    expect(screen.getByText('320ms')).toBeInTheDocument();

    // Input port, output port, and delete button are siblings of the selection button and meet 24px target size
    const inputPort = screen.getByRole('button', { name: '连接到 同步电影 输入端口' });
    const outputPort = screen.getByRole('button', { name: '从 同步电影 输出端口连线' });
    const deleteBtn = screen.getByRole('button', { name: '删除节点 同步电影' });
    for (const btn of [inputPort, outputPort, deleteBtn]) {
      expect(btn.className).toContain('min-h-6');
      expect(btn.className).toContain('min-w-6');
      expect(card.contains(btn)).toBe(false);
    }

    // Keyboard select, nudge (10px and 50px with Shift), and delete
    fireEvent.keyDown(card, { key: 'Enter' });
    expect(props.onSelectEdge).toHaveBeenCalledWith(null);
    expect(props.onSelectNode).toHaveBeenCalledWith('n-task');
    expect(props.announce).toHaveBeenCalledWith('已选中节点「同步电影」');

    fireEvent.keyDown(card, { key: 'ArrowRight' });
    expect(props.onMoveNode).toHaveBeenLastCalledWith('n-task', 210, 120);

    fireEvent.keyDown(card, { key: 'ArrowUp', shiftKey: true });
    expect(props.onMoveNode).toHaveBeenLastCalledWith('n-task', 200, 70);

    fireEvent.keyDown(card, { key: 'Delete' });
    expect(props.onDeleteNode).toHaveBeenCalledWith('n-task');

    // Key events from sibling buttons do not trigger card keyboard shortcuts
    fireEvent.keyDown(deleteBtn, { key: 'ArrowRight' });
    expect(props.onMoveNode).toHaveBeenCalledTimes(2);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('omits input port on trigger nodes and renders True/False ports with pending states on condition nodes', () => {
    const triggerProps = makeCardProps({
      node: {
        id: 'n-trig',
        kind: 'trigger_cron',
        label: '定时触发',
        x: 40,
        y: 80,
        config: { cron: '0 3 * * *' },
        on_error: 'stop',
      },
      run: {
        node_id: 'n-trig',
        kind: 'trigger_cron',
        label: '定时触发',
        status: 'failed',
        duration_ms: 1,
        summary: 'Invalid cron',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
    });
    const { rerender } = render(renderCardElement(triggerProps));

    expect(screen.queryByRole('button', { name: /输入端口/ })).not.toBeInTheDocument();
    expect(screen.getByText('失败')).toBeInTheDocument();

    const condNode: WorkflowNode = {
      id: 'n-cond',
      kind: 'condition',
      label: '存在变更',
      x: 320,
      y: 80,
      config: { rule: 'prev_has_changes' },
      on_error: 'stop',
    };
    const skippedRun: WorkflowNodeRun = {
      node_id: 'n-cond',
      kind: 'condition',
      label: '存在变更',
      status: 'skipped',
      duration_ms: 0,
      summary: 'Skipped',
      strm_created: 0,
      strm_deleted: 0,
      changed_count: 0,
    };
    const condProps = makeCardProps({
      node: condNode,
      run: skippedRun,
      pendingConnection: { sourceId: 'n-cond', sourcePort: 'true' },
    });
    rerender(renderCardElement(condProps));

    const trueBtn = screen.getByRole('button', { name: '从 存在变更 的 True 分支连线' });
    const falseBtn = screen.getByRole('button', { name: '从 存在变更 的 False 分支连线' });
    expect(trueBtn).toHaveAttribute('aria-pressed', 'true');
    expect(falseBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByText('跳过')).toBeInTheDocument();

    fireEvent.pointerDown(falseBtn, { clientX: 550, clientY: 140 });
    expect(condProps.onStartWiring).toHaveBeenCalledWith(
      expect.objectContaining({
        sourceId: 'n-cond',
        sourcePort: 'false',
        hasDragged: false,
      })
    );

    fireEvent.click(trueBtn);
    expect(condProps.onTogglePendingConnection).toHaveBeenCalledWith(condNode, 'true');
  });

  it('completes wiring on pointerUp and pending connection on input port click, and respects suppressNextPortClickRef', () => {
    const suppressRef = { current: true };
    const props = makeCardProps({
      activeWire: { sourceId: 'n-other', sourcePort: 'out' },
      pendingConnection: { sourceId: 'n-other', sourcePort: 'out' },
      suppressNextPortClickRef: suppressRef,
    });

    render(renderCardElement(props));

    // Suppressed port click does not toggle pending connection
    const outputPort = screen.getByRole('button', { name: '从 同步电影 输出端口连线' });
    fireEvent.click(outputPort);
    expect(props.onTogglePendingConnection).not.toHaveBeenCalled();
    expect(suppressRef.current).toBe(false);

    // Input port click completes pending connection
    const inputPort = screen.getByRole('button', { name: '连接到 同步电影 输入端口' });
    fireEvent.click(inputPort);
    expect(props.onCompleteConnection).toHaveBeenCalledWith('n-other', 'out', props.node);

    // Dragged wire pointerUp on input port completes connection and clears wiring
    fireEvent.pointerUp(inputPort);
    expect(props.onCompleteConnection).toHaveBeenCalledTimes(2);
    expect(props.onClearWiring).toHaveBeenCalledTimes(1);

    // Dragged wire pointerUp on the card container also completes connection on non-trigger targets
    const group = screen.getByRole('group', {
      name: '节点：同步电影，执行同步任务，坐标 (200, 120)',
    });
    fireEvent.pointerUp(group);
    expect(props.onCompleteConnection).toHaveBeenCalledTimes(3);
    expect(props.onClearWiring).toHaveBeenCalledTimes(2);
  });

  it('throws when useWorkflowCanvasContext is called outside WorkflowCanvasProvider', () => {
    const errSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      expect(() => renderHook(() => useWorkflowCanvasContext())).toThrow(
        'useWorkflowCanvasContext must be used within WorkflowCanvasProvider'
      );
    } finally {
      errSpy.mockRestore();
    }
  });
});
