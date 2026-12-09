import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { WorkflowsPanel } from './WorkflowsPanel';
import { ConfirmProvider } from './UiPrimitives';
import { clipboardWriteTextMock } from '../test/setup';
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
});
