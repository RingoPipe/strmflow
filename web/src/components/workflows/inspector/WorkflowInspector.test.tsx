import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig, makeDrive, makeTask, makeWorkflow } from '../../../test/fixtures';
import type { WorkflowNode } from '../../../types/workflows';
import { WorkflowInspector } from '../WorkflowInspector';
import { WorkflowStudioProvider } from '../WorkflowStudioProvider';
import type { WorkflowStudioContextValue } from '../workflowStudioContext';

function makeStudioValue(
  overrides: Partial<WorkflowStudioContextValue> = {}
): WorkflowStudioContextValue {
  const draft = overrides.draft ?? makeWorkflow();
  return {
    draft,
    dirty: false,
    saving: false,
    running: false,
    canUndo: false,
    canRedo: false,
    leftCollapsed: false,
    rightCollapsed: false,
    onNameChange: vi.fn(),
    onEnabledChange: vi.fn(),
    onUndo: vi.fn(),
    onRedo: vi.fn(),
    onAddNode: vi.fn(),
    onSave: vi.fn(),
    onRun: vi.fn(),
    onDeleteWorkflow: vi.fn(),
    selectedNode: null,
    rightMode: 'inspector',
    runs: [],
    loadingRuns: false,
    activeRun: null,
    config: makeConfig(),
    drives: [makeDrive()],
    tasks: [makeTask()],
    webhookUrl: 'https://strm.example.com/api/workflows/wf-1/trigger?token=tok',
    visibleWebhookToken: 'tok',
    rotatingToken: false,
    onSetRightMode: vi.fn(),
    onRefreshRuns: vi.fn(),
    onSelectRun: vi.fn(),
    onSelectNode: vi.fn(),
    onDescriptionChange: vi.fn(),
    onCopyWebhook: vi.fn(),
    onRotateWebhookToken: vi.fn(),
    onUpdateSelectedNode: vi.fn(),
    onUpdateSelectedNodeConfig: vi.fn(),
    onConnectNodes: vi.fn(),
    onDeleteNode: vi.fn(),
    onDeleteEdge: vi.fn(),
    ...overrides,
  };
}

function renderInspector(overrides: Partial<WorkflowStudioContextValue> = {}) {
  const props = makeStudioValue(overrides);
  const rendered = render(
    <WorkflowStudioProvider value={props}>
      <WorkflowInspector />
    </WorkflowStudioProvider>
  );
  return {
    ...rendered,
    props,
    rerenderWith: (patch: Partial<WorkflowStudioContextValue>) =>
      rendered.rerender(
        <WorkflowStudioProvider value={{ ...props, ...patch }}>
          <WorkflowInspector />
        </WorkflowStudioProvider>
      ),
  };
}

describe('WorkflowInspector', () => {
  it('switches between inspector and runs modes and refreshes runs', async () => {
    const user = userEvent.setup();
    const { props, rerenderWith } = renderInspector();

    await user.click(screen.getByRole('tab', { name: '运行记录 (0)' }));
    expect(props.onSetRightMode).toHaveBeenCalledWith('runs');
    expect(props.onRefreshRuns).toHaveBeenCalledTimes(1);

    rerenderWith({ rightMode: 'runs' });
    await user.click(screen.getByTitle('刷新运行记录'));
    expect(props.onRefreshRuns).toHaveBeenCalledTimes(2);

    await user.click(screen.getByRole('tab', { name: '节点配置' }));
    expect(props.onSetRightMode).toHaveBeenCalledWith('inspector');
  });

  it('renders workflow overview when no node is selected and handles description/webhook actions', async () => {
    const user = userEvent.setup();
    const { props, rerenderWith } = renderInspector();

    const descInput = screen.getByPlaceholderText('记录此工作流的用途...');
    fireEvent.change(descInput, { target: { value: 'Updated workflow description' } });
    expect(props.onDescriptionChange).toHaveBeenCalledWith('Updated workflow description');

    await user.click(screen.getByTitle('复制 URL'));
    expect(props.onCopyWebhook).toHaveBeenCalledWith('已复制 Webhook 触发 URL');

    await user.click(screen.getByTitle('重置 Webhook 密钥'));
    expect(props.onRotateWebhookToken).toHaveBeenCalledTimes(1);

    // When token is masked, copy button is hidden and masked notice is displayed
    rerenderWith({ visibleWebhookToken: '' });
    expect(screen.queryByTitle('复制 URL')).not.toBeInTheDocument();
    expect(screen.getByText(/已有密钥不回显/)).toBeInTheDocument();
  });

  it('updates node label, coordinates, and nudges by 10px or 50px with Shift', async () => {
    const user = userEvent.setup();
    const node: WorkflowNode = {
      id: 'n2',
      kind: 'task_sync',
      label: '同步电影',
      x: 400,
      y: 80,
      config: { task_id: 'task-1', mode: 'full_tree', dry_run: false },
      on_error: 'stop',
    };
    const { props } = renderInspector({ selectedNode: node });

    expect(screen.getByText('执行同步任务')).toBeInTheDocument();
    expect(screen.getByText('n2')).toBeInTheDocument();

    const labelInput = screen.getByDisplayValue('同步电影');
    fireEvent.change(labelInput, { target: { value: '同步剧集' } });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith(
      { label: '同步剧集' },
      { coalesceKey: 'node:n2:label' }
    );

    fireEvent.change(screen.getByLabelText('X 坐标'), { target: { value: '425.4' } });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ x: 425 }, true);

    fireEvent.change(screen.getByLabelText('Y 坐标'), { target: { value: '120' } });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ y: 120 }, true);

    await user.click(screen.getByRole('button', { name: '上移节点' }));
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ y: 70 }, true);

    fireEvent.click(screen.getByRole('button', { name: '右移节点' }), { shiftKey: true });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ x: 450 }, true);
  });

  it('manages condition branch connections, error policy visibility, and node deletion', async () => {
    const user = userEvent.setup();
    const condNode: WorkflowNode = {
      id: 'c1',
      kind: 'condition',
      label: '条件分支',
      x: 200,
      y: 100,
      config: { rule: 'prev_has_changes' },
      on_error: 'stop',
    };
    const notifyNode: WorkflowNode = {
      id: 'm1',
      kind: 'notify_message',
      label: '推送消息',
      x: 500,
      y: 100,
      config: { title: 'Hi', body: 'Done' },
      on_error: 'continue',
    };
    const triggerNode: WorkflowNode = {
      id: 't1',
      kind: 'trigger_manual',
      label: '手动触发',
      x: 40,
      y: 100,
      config: {},
      on_error: 'stop',
    };
    const draft = makeWorkflow({
      nodes: [triggerNode, condNode, notifyNode],
      edges: [{ id: 'e-true', source: 'c1', source_port: 'true', target: 'm1' }],
    });

    const { props, rerenderWith } = renderInspector({ draft, selectedNode: condNode });

    // Existing True edge shown with True badge and delete button
    expect(screen.getByText('True')).toBeInTheDocument();
    await user.click(screen.getByLabelText('删除到 推送消息 的连线'));
    expect(props.onDeleteEdge).toHaveBeenCalledWith('e-true');

    // Switch to False branch and connect to notifyNode
    await user.selectOptions(screen.getByLabelText('选择分支端口'), 'false');
    await user.selectOptions(screen.getByLabelText('选择目标节点'), 'm1');
    await user.click(screen.getByRole('button', { name: '添加连线' }));
    expect(props.onConnectNodes).toHaveBeenCalledWith('c1', 'false', 'm1');

    // Non-trigger node shows error policy selector
    const errorSelect = screen.getByDisplayValue('中止下游分支（默认）');
    await user.selectOptions(errorSelect, 'continue');
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ on_error: 'continue' }, true);

    // Delete node button invokes onDeleteNode
    await user.click(screen.getByRole('button', { name: '删除节点' }));
    expect(props.onDeleteNode).toHaveBeenCalledWith('c1');

    // Trigger node hides error policy selector
    rerenderWith({ selectedNode: triggerNode });
    expect(screen.queryByText('节点出错时策略')).not.toBeInTheDocument();
  });

  it('exposes accessible names on inspector icon-only buttons and passes axe in overview and node views', async () => {
    const { container, rerenderWith } = renderInspector();

    const copyBtn = screen.getByRole('button', { name: '复制 URL' });
    expect(copyBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    const rotateBtn = screen.getByRole('button', { name: '重置 Webhook 密钥' });
    expect(rotateBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const overviewResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(overviewResults.violations).toEqual([]);

    rerenderWith({ rightMode: 'runs' });
    const refreshBtn = screen.getByRole('button', { name: '刷新运行记录' });
    expect(refreshBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    const selectedNode: WorkflowNode = {
      id: 'n-a11y',
      kind: 'task_sync',
      label: '同步电影',
      x: 100,
      y: 100,
      config: { task_id: 'task-1', mode: 'full_tree', dry_run: false },
      on_error: 'stop',
    };
    rerenderWith({ rightMode: 'inspector', selectedNode });
    expect(screen.getByLabelText('节点显示名称')).toHaveValue('同步电影');
    expect(screen.getByLabelText('节点出错时策略')).toHaveValue('stop');

    const nodeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(nodeResults.violations).toEqual([]);
  });

  it('supports system health trigger events with optional account, pool, and mount filters', async () => {
    const user = userEvent.setup();
    const configWithMount = makeConfig({
      mount_checks: [
        {
          id: 'mc-1',
          name: 'CloudDrive2 Mount',
          enabled: true,
          sign_file: '/mnt/cd2/.ready',
          sign_file_url: '',
        },
      ],
    });
    const baseTrigger: WorkflowNode = {
      id: 't-evt',
      kind: 'trigger_event',
      label: '系统健康触发',
      x: 40,
      y: 80,
      config: { event_type: 'pool_degraded' },
      on_error: 'stop',
    };

    const { props, rerenderWith } = renderInspector({
      config: configWithMount,
      selectedNode: baseTrigger,
    });

    const eventSelect = screen.getByLabelText('监听内部事件');
    expect(eventSelect).toHaveValue('pool_degraded');
    expect(screen.getByRole('option', { name: 'Google 账号池降级 / 异常' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: 'Push Watch 通道续期失败' })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: '云盘挂载点掉盘' })).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('限定账号 ID（留空不限）'), {
      target: { value: 'acc-1' },
    });
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({ account_id: 'acc-1' });

    fireEvent.change(screen.getByLabelText('限定账号池 ID（留空不限）'), {
      target: { value: 'pool-1' },
    });
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({ pool_id: 'pool-1' });

    rerenderWith({
      config: configWithMount,
      selectedNode: {
        ...baseTrigger,
        config: { event_type: 'pool_degraded', account_id: 'acc-1', pool_id: 'pool-1' },
      },
    });
    await user.selectOptions(eventSelect, 'mount_dropped');
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({
      event_type: 'mount_dropped',
      account_id: '',
      pool_id: '',
    });

    rerenderWith({
      config: configWithMount,
      selectedNode: { ...baseTrigger, config: { event_type: 'mount_dropped' } },
    });
    await user.selectOptions(screen.getByLabelText('限定掉盘检测规则（留空不限）'), 'mc-1');
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({ mount_rule_id: 'mc-1' });

    rerenderWith({
      config: configWithMount,
      selectedNode: {
        ...baseTrigger,
        config: { event_type: 'mount_dropped', mount_rule_id: 'mc-1' },
      },
    });
    await user.selectOptions(eventSelect, 'watch_renewal_failed');
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({
      event_type: 'watch_renewal_failed',
      mount_rule_id: '',
    });

    rerenderWith({
      config: configWithMount,
      selectedNode: {
        ...baseTrigger,
        config: { event_type: 'watch_renewal_failed', drive_id: 'drv-1' },
      },
    });
    await user.selectOptions(eventSelect, 'pool_degraded');
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({
      event_type: 'pool_degraded',
      drive_id: '',
    });

    rerenderWith({
      config: configWithMount,
      selectedNode: {
        ...baseTrigger,
        config: { event_type: 'pool_degraded', account_id: 'acc-1' },
      },
    });
    await user.selectOptions(eventSelect, 'drive_push_completed');
    expect(props.onUpdateSelectedNodeConfig).toHaveBeenCalledWith({
      event_type: 'drive_push_completed',
      account_id: '',
    });
  });

  it('handles all position nudges, ignores invalid coordinate input, renders dangling edge targets, and forwards webhook copy', async () => {
    const user = userEvent.setup();
    const webhookNode: WorkflowNode = {
      id: 'w1',
      kind: 'trigger_webhook',
      label: 'Webhook 触发',
      x: 100,
      y: 200,
      config: {},
      on_error: 'stop',
    };
    const draft = makeWorkflow({
      nodes: [webhookNode],
      edges: [{ id: 'e-dangling', source: 'w1', source_port: 'out', target: 'missing-node-id' }],
    });
    const { props } = renderInspector({ draft, selectedNode: webhookNode });

    expect(screen.getByText('missing-node-id')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '添加连线' })).toBeDisabled();

    fireEvent.change(screen.getByLabelText('X 坐标'), { target: { value: '' } });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ x: 0 }, true);
    fireEvent.change(screen.getByLabelText('Y 坐标'), { target: { value: '' } });
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ y: 0 }, true);

    await user.click(screen.getByRole('button', { name: '下移节点' }));
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ y: 210 }, true);

    await user.click(screen.getByRole('button', { name: '左移节点' }));
    expect(props.onUpdateSelectedNode).toHaveBeenCalledWith({ x: 90 }, true);

    await user.click(screen.getByTitle('复制触发地址'));
    expect(props.onCopyWebhook).toHaveBeenCalledWith('已复制触发地址');
  });
});
