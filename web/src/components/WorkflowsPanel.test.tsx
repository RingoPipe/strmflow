import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { WorkflowsPanel } from './workflows';
import { ConfirmProvider } from './ui/ConfirmDialog';
import {
  installFetchRouter,
  makeConfig,
  makeDrive,
  makeTask,
  makeWorkflow,
} from '../test/fixtures';

describe('WorkflowsPanel DAG interactions and trigger editors', () => {
  it('prevents duplicate edges, supports node/edge deletion, auto-layout, cron/webhook updates, and persists via PUT', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const wf = makeWorkflow({
      id: 'wf-1',
      name: 'Nightly Sync',
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_cron',
          label: '定时触发',
          x: 500,
          y: 300,
          config: { cron: '0 3 * * *' },
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'task_sync',
          label: '同步电影',
          x: 100,
          y: 400,
          config: { task_id: 'task-1', mode: 'full_tree', dry_run: false },
          on_error: 'stop',
        },
        {
          id: 'n3',
          kind: 'notify_message',
          label: '推送消息',
          x: 20,
          y: 20,
          config: { title: 'Done', body: '{{summary}}' },
          on_error: 'continue',
        },
      ],
      edges: [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }],
    });

    const calls = installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-1/runs': () => [],
      'PUT /api/workflows/wf-1': (req) => req.body,
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={notify}
        />
      </ConfirmProvider>
    );

    // Wait for workflow to load and display webhook URL in default inspector
    const webhookCopyBtn = await screen.findByTitle('复制 URL');
    const webhookInput = screen.getByDisplayValue(/\/api\/workflows\/wf-1\/trigger/);
    expect(webhookInput).toBeInTheDocument();
    await user.click(webhookCopyBtn);
    expect(notify).toHaveBeenCalledWith('success', '已复制 Webhook 触发 URL');

    // Select cron trigger node on canvas
    await user.click(screen.getByText('定时触发'));

    // Duplicate-edge prevention: n2 is already connected from n1 so it is excluded from available targets
    const targetSelect = screen.getByLabelText('选择目标节点');
    expect(screen.queryByRole('option', { name: '同步电影' })).not.toBeInTheDocument();

    // Update cron expression via preset button and custom input
    await user.click(screen.getByRole('button', { name: '每 6 小时' }));
    const cronInput = screen.getByPlaceholderText('0 3 * * *');
    expect(cronInput).toHaveValue('0 */6 * * *');

    // Connect n1 -> n3 (new valid edge) and confirm n3 is then excluded to prevent duplicates
    await user.selectOptions(targetSelect, 'n3');
    await user.click(screen.getByRole('button', { name: '添加连线' }));
    expect(screen.queryByRole('option', { name: '推送消息' })).not.toBeInTheDocument();

    // Delete newly created edge from n1 inspector
    await user.click(screen.getByLabelText('删除到 推送消息 的连线'));
    expect(screen.queryByLabelText('删除到 推送消息 的连线')).not.toBeInTheDocument();

    // Trigger Auto-Layout on canvas -> n1 should move to topological layer 0 (x=40, y=50)
    await user.click(screen.getByRole('button', { name: /自动排版/ }));
    expect(screen.getByLabelText('X 坐标')).toHaveValue(40);
    expect(screen.getByLabelText('Y 坐标')).toHaveValue(50);

    // Delete n3 via its accessible canvas delete button
    await user.click(screen.getByRole('button', { name: '删除节点 推送消息' }));
    expect(screen.queryByRole('button', { name: '删除节点 推送消息' })).not.toBeInTheDocument();

    // Save draft and verify outbound PUT /api/workflows/wf-1 payload
    await user.click(screen.getByRole('button', { name: /保存/ }));
    await waitFor(() => {
      const saveCall = calls.find((c) => c.method === 'PUT' && c.url === '/api/workflows/wf-1');
      expect(saveCall).toBeDefined();
      expect(saveCall?.body.nodes).toHaveLength(2);
      expect(saveCall?.body.edges).toHaveLength(1);
      expect(saveCall?.body.nodes[0].config.cron).toBe('0 */6 * * *');
      expect(saveCall?.body.nodes[0].x).toBe(40);
      expect(saveCall?.body.nodes[0].y).toBe(50);
    });
  });

  it('supports toolbar Undo/Redo and Ctrl+Z/Ctrl+Shift+Z across add, move, edge, layout, and delete', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({
      id: 'wf-undo',
      name: 'Undo Flow',
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: '手动触发',
          x: 60,
          y: 120,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'notify_message',
          label: '推送消息',
          x: 400,
          y: 260,
          config: { title: 'Hi', body: 'Done' },
          on_error: 'continue',
        },
      ],
      edges: [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }],
    });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-undo/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    const undoBtn = await screen.findByRole('button', { name: '撤销' });
    const redoBtn = screen.getByRole('button', { name: '重做' });
    expect(undoBtn).toBeDisabled();
    expect(redoBtn).toBeDisabled();

    // Workflow list item is a semantic <button>
    const sidebarRow = screen.getByRole('button', { name: /Undo Flow/ });
    expect(sidebarRow.tagName).toBe('BUTTON');

    // Add a node via the accessible Add Node popover
    await user.click(screen.getByRole('button', { name: /添加节点/ }));
    const menu = screen.getByRole('menu', { name: '添加节点菜单' });
    expect(menu).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: '延时等待' }));
    expect(screen.getByRole('button', { name: /节点：延时等待/ })).toBeInTheDocument();
    expect(undoBtn).toBeEnabled();

    // Undo addition via toolbar button
    await user.click(undoBtn);
    expect(screen.queryByRole('button', { name: /节点：延时等待/ })).not.toBeInTheDocument();
    expect(redoBtn).toBeEnabled();

    // Redo addition via Ctrl+Shift+Z
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true, shiftKey: true });
    expect(screen.getByRole('button', { name: /节点：延时等待/ })).toBeInTheDocument();

    // Auto-layout then undo via Ctrl+Z
    await user.click(screen.getByRole('button', { name: '自动排版' }));
    const n1Node = screen.getByRole('group', { name: /节点：手动触发/ });
    expect(n1Node.style.left).toBe('40px');
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
    expect(screen.getByRole('group', { name: /节点：手动触发/ }).style.left).toBe('60px');

    // Delete node n2, then undo to restore both node and its edge
    await user.click(screen.getByRole('button', { name: '删除节点 推送消息' }));
    expect(screen.queryByRole('button', { name: /节点：推送消息/ })).not.toBeInTheDocument();
    await user.click(undoBtn);
    expect(screen.getByRole('button', { name: /节点：推送消息/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /连线：手动触发 到 推送消息/ })).toBeInTheDocument();

    // Dirty state registers beforeunload listener
    const unloadEvent = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(unloadEvent);
    expect(unloadEvent.defaultPrevented).toBe(true);
  });

  it('manages focus, search filtering, Escape dismissal, and outside-click dismissal in Add Node popover', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-pop', name: 'Popover Flow' });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-pop/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    const trigger = await screen.findByRole('button', { name: /添加节点/ });
    await user.click(trigger);

    const searchInput = screen.getByLabelText('搜索节点');
    await waitFor(() => {
      expect(searchInput).toHaveFocus();
    });

    // Search filters menu items
    await user.type(searchInput, 'Emby');
    expect(screen.getByRole('menuitem', { name: 'Emby 强制刷新' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '手动触发' })).not.toBeInTheDocument();

    // Escape closes menu and returns focus to trigger
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu', { name: '添加节点菜单' })).not.toBeInTheDocument();
    await waitFor(() => {
      expect(trigger).toHaveFocus();
    });

    // Reopen and dismiss via outside pointerdown
    await user.click(trigger);
    const reopenedMenu = screen.getByRole('menu', { name: '添加节点菜单' });
    expect(reopenedMenu).toBeInTheDocument();
    expect(reopenedMenu.innerHTML).not.toContain('text-slate-400');
    expect(reopenedMenu.innerHTML).not.toContain('placeholder:text-slate-400');
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole('menu', { name: '添加节点菜单' })).not.toBeInTheDocument();

    // Reopen and dismiss when Tab moves focus outside the popover wrapper
    await user.click(trigger);
    expect(screen.getByRole('menu', { name: '添加节点菜单' })).toBeInTheDocument();
    const saveBtn = screen.getByRole('button', { name: /保存/ });
    fireEvent.blur(screen.getByLabelText('搜索节点'), { relatedTarget: saveBtn });
    expect(screen.queryByRole('menu', { name: '添加节点菜单' })).not.toBeInTheDocument();
  });

  it('provides an unscaled inspector delete button, enforces 24x24px canvas control targets, and preserves port click wiring', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({
      id: 'wf-a11y',
      name: 'Target Size Flow',
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: '手动触发',
          x: 60,
          y: 120,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'condition',
          label: '条件判断',
          x: 360,
          y: 120,
          config: { rule: 'prev_has_changes', threshold: 1 },
          on_error: 'stop',
        },
        {
          id: 'n3',
          kind: 'notify_message',
          label: '推送消息',
          x: 660,
          y: 120,
          config: { title: 'Hi', body: 'Done' },
          on_error: 'continue',
        },
      ],
      edges: [],
    });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-a11y/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    // Wait for canvas to load
    const deleteNodeBtn = await screen.findByRole('button', { name: '删除节点 条件判断' });
    expect(deleteNodeBtn).toHaveClass('h-6', 'w-6', 'min-h-6', 'min-w-6');

    // Verify floating toolbar icon buttons are >= 24x24px (h-7 w-7 min-h-6 min-w-6) and pan group uses gap-1
    for (const label of [
      '缩小画布',
      '放大画布',
      '适配画布视野',
      '向上平移画布',
      '向下平移画布',
      '向左平移画布',
      '向右平移画布',
    ]) {
      const btn = screen.getByRole('button', { name: label });
      expect(btn).toHaveClass('h-7', 'w-7', 'min-h-6', 'min-w-6');
    }
    expect(screen.getByRole('button', { name: '自动排版' })).toHaveClass('h-7', 'min-h-6');
    expect(screen.getByRole('group', { name: '画布平移控制' })).toHaveClass('gap-1');

    // Verify input, output, True, and False port buttons use 24x24px transparent wrappers around compact visual dots
    const triggerOutPort = screen.getByRole('button', { name: '从 手动触发 输出端口连线' });
    const condInPort = screen.getByRole('button', { name: '连接到 条件判断 输入端口' });
    const condTruePort = screen.getByRole('button', { name: '从 条件判断 的 True 分支连线' });
    const condFalsePort = screen.getByRole('button', { name: '从 条件判断 的 False 分支连线' });
    const notifyInPort = screen.getByRole('button', { name: '连接到 推送消息 输入端口' });

    for (const portBtn of [triggerOutPort, condInPort, condTruePort, condFalsePort, notifyInPort]) {
      expect(portBtn).toHaveClass('h-6', 'w-6', 'min-h-6', 'min-w-6');
      const innerDot = portBtn.querySelector('span[aria-hidden="true"]');
      expect(innerDot).not.toBeNull();
    }
    expect(triggerOutPort).toHaveClass('-right-3');
    expect(condInPort).toHaveClass('-left-3');
    expect(condTruePort).toHaveClass('-right-3');
    expect(condFalsePort).toHaveClass('-right-3');

    // Verify click-to-connect wiring still works through wrapped port buttons
    await user.click(triggerOutPort);
    expect(triggerOutPort).toHaveAttribute('aria-pressed', 'true');
    await user.click(condInPort);
    expect(screen.getByRole('button', { name: /连线：手动触发 到 条件判断/ })).toBeInTheDocument();

    await user.click(condTruePort);
    expect(condTruePort).toHaveAttribute('aria-pressed', 'true');
    await user.click(notifyInPort);
    expect(
      screen.getByRole('button', { name: /连线：条件判断 \(True 分支\) 到 推送消息/ })
    ).toBeInTheDocument();

    // Select condition node and delete it via the unscaled inspector 删除节点 button
    await user.click(screen.getByRole('button', { name: /节点：条件判断/ }));
    const inspectorDeleteBtn = screen.getByRole('button', { name: '删除节点' });
    expect(inspectorDeleteBtn).toHaveClass('h-7', 'w-full');
    await user.click(inspectorDeleteBtn);

    // Node and both incident edges are removed, and inspector returns to workflow overview
    expect(screen.queryByRole('button', { name: /节点：条件判断/ })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /连线：手动触发 到 条件判断/ })
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /连线：条件判断 \(True 分支\) 到 推送消息/ })
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '删除节点' })).not.toBeInTheDocument();

    // Undo restores the deleted node and its edges
    await user.click(screen.getByRole('button', { name: '撤销' }));
    expect(screen.getByRole('button', { name: /节点：条件判断/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /连线：手动触发 到 条件判断/ })).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /连线：条件判断 \(True 分支\) 到 推送消息/ })
    ).toBeInTheDocument();
  });

  it('resets canvas pan, zoom, and pendingConnection when switching workflows', async () => {
    const user = userEvent.setup();
    const wfA = makeWorkflow({ id: 'wf-a', name: 'Workflow A' });
    const wfB = makeWorkflow({ id: 'wf-b', name: 'Workflow B' });

    installFetchRouter({
      'GET /api/workflows': () => [wfA, wfB],
      'GET /api/workflows/wf-a/runs': () => [],
      'GET /api/workflows/wf-b/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await screen.findByDisplayValue('Workflow A');

    // Zoom, pan, and start a pending connection on Workflow A
    await user.click(screen.getByRole('button', { name: '放大画布' }));
    await user.click(screen.getByRole('button', { name: '向上平移画布' }));
    const triggerOutPort = screen.getByRole('button', { name: '从 每晚定时 输出端口连线' });
    await user.click(triggerOutPort);

    expect(screen.getByTestId('workflow-canvas-transform').style.transform).toBe(
      'translate(48px, 88px) scale(1.1)'
    );
    expect(screen.getByText(/正在从「每晚定时」连线/)).toBeInTheDocument();

    // Switch to Workflow B -> canvas remounts with clean viewport and no pending connection
    await user.click(screen.getByRole('button', { name: /Workflow B/ }));
    await screen.findByDisplayValue('Workflow B');

    expect(screen.getByTestId('workflow-canvas-transform').style.transform).toBe(
      'translate(48px, 48px) scale(1)'
    );
    expect(screen.getByText('100%')).toBeInTheDocument();
    expect(screen.queryAllByText(/正在从「每晚定时」/)).toHaveLength(0);
  });

  it('tracks undo/redo for toolbar and inspector edits and clears dirty badge when undone to baseline', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({
      id: 'wf-meta',
      name: 'Alpha Flow',
      description: 'Initial desc',
      enabled: true,
    });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-meta/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    const nameInput = await screen.findByLabelText('工作流名称');
    const undoBtn = screen.getByRole('button', { name: '撤销' });
    const redoBtn = screen.getByRole('button', { name: '重做' });
    expect(screen.queryByText('未保存')).not.toBeInTheDocument();

    // Edit workflow name, toggle enabled, and edit description
    fireEvent.change(nameInput, { target: { value: 'Beta Flow' } });
    expect(screen.getByText('未保存')).toBeInTheDocument();
    expect(undoBtn).toBeEnabled();

    await user.click(screen.getByRole('switch'));
    expect(screen.getByText('已停用')).toBeInTheDocument();

    const descInput = screen.getByPlaceholderText('记录此工作流的用途...');
    fireEvent.change(descInput, { target: { value: 'Updated desc' } });
    expect(descInput).toHaveValue('Updated desc');

    // Select non-trigger node n2 and edit label, on_error, and config
    await user.click(screen.getByRole('button', { name: /节点：同步电影/ }));
    const labelInput = screen.getByDisplayValue('同步电影');
    fireEvent.change(labelInput, { target: { value: '同步剧集' } });
    expect(labelInput).toHaveValue('同步剧集');

    const errorSelect = screen.getByDisplayValue('中止下游分支（默认）');
    await user.selectOptions(errorSelect, 'continue');
    expect(errorSelect).toHaveValue('continue');

    const dryRunToggle = screen.getByRole('switch', { name: '演练模式 (Dry-Run)' });
    await user.click(dryRunToggle);
    expect(dryRunToggle).toHaveAttribute('aria-checked', 'true');

    // Undo all 6 discrete/distinct edits in reverse order
    await user.click(undoBtn);
    expect(dryRunToggle).toHaveAttribute('aria-checked', 'false');

    await user.click(undoBtn);
    expect(errorSelect).toHaveValue('stop');

    await user.click(undoBtn);
    expect(screen.getByDisplayValue('同步电影')).toBeInTheDocument();

    // Deselect node to inspect description
    fireEvent.pointerDown(screen.getByTestId('workflow-canvas-transform'), {
      clientX: 10,
      clientY: 10,
    });
    await user.click(undoBtn);
    expect(screen.getByPlaceholderText('记录此工作流的用途...')).toHaveValue('Initial desc');

    await user.click(undoBtn);
    expect(screen.getByRole('switch')).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByText('已停用')).not.toBeInTheDocument();

    await user.click(undoBtn);
    expect(nameInput).toHaveValue('Alpha Flow');
    expect(screen.queryByText('未保存')).not.toBeInTheDocument();

    // Redo restores dirty badge
    await user.click(redoBtn);
    expect(nameInput).toHaveValue('Beta Flow');
    expect(screen.getByText('未保存')).toBeInTheDocument();
  });

  it('scopes fixed height, clipping, and inspector scrolling to xl while capping mobile workflow list height', async () => {
    const wf = makeWorkflow({ id: 'wf-layout', name: 'Responsive Flow' });

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-layout/runs': () => [],
    });

    const { container } = render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await screen.findByDisplayValue('Responsive Flow');

    const outerPanel = container.firstElementChild;
    expect(outerPanel).toHaveClass('h-auto', 'xl:h-full', 'xl:min-h-[600px]');
    expect(outerPanel).not.toHaveClass('h-[calc(100vh-116px)]', 'min-h-[600px]');

    const workflowListItem = screen.getByRole('button', { name: /Responsive Flow/ });
    expect(workflowListItem.parentElement).toHaveClass(
      'overflow-y-auto',
      'max-h-64',
      'lg:max-h-none'
    );

    const editorBody = container.querySelector('.rounded-b-xl');
    expect(editorBody).toHaveClass('xl:overflow-hidden');
    expect(editorBody).not.toHaveClass('overflow-hidden');

    const canvasWrapper = editorBody?.firstElementChild;
    expect(canvasWrapper).toHaveClass(
      'h-[380px]',
      'sm:h-[420px]',
      'xl:h-auto',
      'xl:flex-1',
      'xl:min-h-0',
      'relative'
    );

    const inspectorWrapper = editorBody?.lastElementChild;
    expect(inspectorWrapper).toHaveAttribute('data-testid', 'workflow-right-sidebar');
    expect(inspectorWrapper).toHaveAttribute('data-state', 'open');
    const inspectorRoot = inspectorWrapper?.firstElementChild;
    expect(inspectorRoot).toHaveClass(
      'w-full',
      'xl:w-80',
      'xl:shrink-0',
      'xl:min-h-0',
      'xl:overflow-hidden'
    );
    expect(inspectorRoot).not.toHaveClass('shrink-0', 'overflow-hidden');

    const inspectorBody = inspectorRoot?.lastElementChild;
    expect(inspectorBody).toHaveClass('flex-1', 'xl:overflow-y-auto');
    expect(inspectorBody).not.toHaveClass('overflow-y-auto');
  });

  it('toggles left and right sidebar collapsed states with inert, aria-hidden, and width classes', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-sidebar', name: 'Sidebar Flow' });
    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-sidebar/runs': () => [],
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await screen.findByDisplayValue('Sidebar Flow');

    const leftSidebar = screen.getByTestId('workflow-left-sidebar');
    const rightSidebar = screen.getByTestId('workflow-right-sidebar');

    expect(leftSidebar).toHaveAttribute('data-state', 'open');
    expect(leftSidebar).not.toHaveAttribute('aria-hidden');
    expect(leftSidebar).not.toHaveAttribute('inert');
    expect(leftSidebar).toHaveClass('lg:w-64', 'opacity-100');

    expect(rightSidebar).toHaveAttribute('data-state', 'open');
    expect(rightSidebar).not.toHaveAttribute('aria-hidden');
    expect(rightSidebar).not.toHaveAttribute('inert');
    expect(rightSidebar).toHaveClass('xl:w-80', 'opacity-100');

    await user.click(screen.getByRole('button', { name: '折叠工作流列表' }));
    expect(leftSidebar).toHaveAttribute('data-state', 'closed');
    expect(leftSidebar).toHaveAttribute('aria-hidden', 'true');
    expect(leftSidebar).toHaveAttribute('inert');
    expect(leftSidebar).toHaveClass('lg:w-0', 'opacity-0', 'pointer-events-none');

    await user.click(screen.getByRole('button', { name: '折叠右侧配置栏' }));
    expect(rightSidebar).toHaveAttribute('data-state', 'closed');
    expect(rightSidebar).toHaveAttribute('aria-hidden', 'true');
    expect(rightSidebar).toHaveAttribute('inert');
    expect(rightSidebar).toHaveClass('xl:w-0', 'opacity-0', 'pointer-events-none');

    await user.click(screen.getByRole('button', { name: '展开工作流列表' }));
    expect(leftSidebar).toHaveAttribute('data-state', 'open');
    expect(leftSidebar).not.toHaveAttribute('aria-hidden');
    expect(leftSidebar).not.toHaveAttribute('inert');

    await user.click(screen.getByRole('button', { name: '展开右侧配置栏' }));
    expect(rightSidebar).toHaveAttribute('data-state', 'open');
    expect(rightSidebar).not.toHaveAttribute('aria-hidden');
    expect(rightSidebar).not.toHaveAttribute('inert');
  });

  it('re-applies inert to a collapsed right sidebar after draft unmounts and remounts', async () => {
    const user = userEvent.setup();
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'First Flow' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Second Flow' });
    let currentWorkflows = [wf1];

    installFetchRouter({
      'GET /api/workflows': () => currentWorkflows,
      'GET /api/workflows/wf-1/runs': () => [],
      'GET /api/workflows/wf-2/runs': () => [],
      'DELETE /api/workflows/wf-1': () => {
        currentWorkflows = [];
        return { ok: true };
      },
      'POST /api/workflows': () => {
        currentWorkflows = [wf2];
        return wf2;
      },
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await screen.findByDisplayValue('First Flow');

    await user.click(screen.getByRole('button', { name: '折叠右侧配置栏' }));
    const initialRight = screen.getByTestId('workflow-right-sidebar');
    expect(initialRight).toHaveAttribute('data-state', 'closed');
    expect(initialRight).toHaveAttribute('aria-hidden', 'true');
    expect(initialRight).toHaveAttribute('inert');
    expect(initialRight.inert).toBe(true);

    await user.click(screen.getByRole('button', { name: '删除此工作流' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    const createBlankBtn = await screen.findByRole('button', { name: /新建空白画布/ });
    expect(screen.queryByTestId('workflow-right-sidebar')).not.toBeInTheDocument();

    await user.click(createBlankBtn);
    await screen.findByDisplayValue('Second Flow');

    const remountedRight = screen.getByTestId('workflow-right-sidebar');
    expect(remountedRight).not.toBe(initialRight);
    expect(remountedRight).toHaveAttribute('data-state', 'closed');
    expect(remountedRight).toHaveAttribute('aria-hidden', 'true');
    expect(remountedRight).toHaveAttribute('inert');
    expect(remountedRight.inert).toBe(true);
    expect(remountedRight).toHaveClass('xl:w-0', 'opacity-0', 'pointer-events-none');
  });

  it('renders sidebar and workspace skeletons while listWorkflows is pending and shows empty state after empty resolution', async () => {
    let resolveWorkflows!: (value: ReturnType<typeof makeWorkflow>[]) => void;
    installFetchRouter({
      'GET /api/workflows': () =>
        new Promise<ReturnType<typeof makeWorkflow>[]>((resolve) => {
          resolveWorkflows = resolve;
        }),
    });

    const { container } = render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    const statuses = screen.getAllByRole('status');
    expect(statuses.length).toBeGreaterThanOrEqual(2);
    statuses.forEach((el) => expect(el).toHaveAttribute('aria-busy', 'true'));
    expect(screen.queryByText('还没有工作流')).not.toBeInTheDocument();
    expect(screen.queryByText('可视化工作流编排器')).not.toBeInTheDocument();
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);

    resolveWorkflows([]);
    expect(await screen.findByText('还没有工作流')).toBeInTheDocument();
  });

  it('shows SkeletonListRows in WorkflowRunsPanel while listWorkflowRuns is pending on tab switch', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-runs', name: 'Runs Flow' });
    let resolveRuns!: (value: unknown[]) => void;

    installFetchRouter({
      'GET /api/workflows': () => [wf],
      'GET /api/workflows/wf-runs/runs': () =>
        new Promise<unknown[]>((resolve) => {
          resolveRuns = resolve;
        }),
    });

    render(
      <ConfirmProvider>
        <WorkflowsPanel
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onTriggerJobPoll={vi.fn()}
          notify={vi.fn()}
        />
      </ConfirmProvider>
    );

    await screen.findByDisplayValue('Runs Flow');
    await user.click(screen.getByRole('tab', { name: /运行记录/ }));

    const runsPanel = screen.getByRole('tabpanel');
    const status = within(runsPanel).getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByText('暂无运行记录')).not.toBeInTheDocument();

    resolveRuns([]);
    expect(await screen.findByText('暂无运行记录')).toBeInTheDocument();
  });
});
