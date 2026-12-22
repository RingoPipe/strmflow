import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig, makeDrive, makeTask } from '../../../test/fixtures';
import type { WorkflowNode } from '../../../types/workflows';
import { NodeKindConfigEditor } from '../NodeKindConfigEditor';

function makeNode(kind: string, config: Record<string, unknown> = {}): WorkflowNode {
  return {
    id: 'n1',
    kind,
    label: 'Test Node',
    x: 100,
    y: 100,
    config,
    on_error: 'stop',
  };
}

function renderEditor(
  selectedNode: WorkflowNode,
  overrides: Partial<Parameters<typeof NodeKindConfigEditor>[0]> = {}
) {
  const props: Parameters<typeof NodeKindConfigEditor>[0] = {
    selectedNode,
    config: makeConfig({
      emby_servers: [
        {
          id: 'emby-1',
          name: 'Main Emby',
          enabled: true,
          host: 'http://emby:8096',
          public_host: '',
          api_key: 'k1',
          time_delay: 0,
          refresh_on_strm: true,
          refresh_on_metadata: false,
          refresh_on_wash: false,
          path_mappings: [],
        },
      ],
    }),
    drives: [makeDrive({ drive_id: 'drv-1', drive_name: 'Anime Drive' })],
    tasks: [makeTask({ id: 'task-1', name: 'Movies Sync' })],
    webhookUrl: 'https://strm.example.com/api/workflows/wf-1/trigger?token=tok',
    visibleWebhookToken: 'tok',
    rotatingToken: false,
    onUpdateConfig: vi.fn(),
    onCopyWebhook: vi.fn(),
    onRotateWebhookToken: vi.fn(),
    ...overrides,
  };
  return { ...render(<NodeKindConfigEditor {...props} />), props };
}

describe('NodeKindConfigEditor', () => {
  it('edits trigger_cron, trigger_webhook, and trigger_event configs', async () => {
    const user = userEvent.setup();

    // trigger_cron
    const { props: cronProps, unmount } = renderEditor(
      makeNode('trigger_cron', { cron: '0 3 * * *' })
    );
    await user.click(screen.getByRole('button', { name: '每 30 分钟' }));
    expect(cronProps.onUpdateConfig).toHaveBeenCalledWith({ cron: '*/30 * * * *' });
    unmount();

    // trigger_webhook
    const { props: whProps, unmount: unmountWh } = renderEditor(makeNode('trigger_webhook'));
    await user.click(screen.getByTitle('复制触发地址'));
    expect(whProps.onCopyWebhook).toHaveBeenCalledTimes(1);
    await user.click(screen.getByTitle('重置 Webhook 密钥'));
    expect(whProps.onRotateWebhookToken).toHaveBeenCalledTimes(1);
    unmountWh();

    // trigger_event
    const { props: evProps } = renderEditor(
      makeNode('trigger_event', { event_type: 'drive_push_completed', drive_id: '', task_id: '' })
    );
    const selects = screen.getAllByRole('combobox');
    await user.selectOptions(selects[0], 'task_completed');
    expect(evProps.onUpdateConfig).toHaveBeenCalledWith({ event_type: 'task_completed' });
    await user.selectOptions(selects[1], 'drv-1');
    expect(evProps.onUpdateConfig).toHaveBeenCalledWith({ drive_id: 'drv-1' });
    await user.selectOptions(selects[2], 'task-1');
    expect(evProps.onUpdateConfig).toHaveBeenCalledWith({ task_id: 'task-1' });
  });

  it('edits condition (threshold & keyword branches) and delay configs', async () => {
    const user = userEvent.setup();

    // condition with threshold
    const {
      props: condProps,
      rerender,
      unmount,
    } = renderEditor(makeNode('condition', { rule: 'prev_strm_created_gte', threshold: 3 }));
    const thresholdInput = screen.getByRole('spinbutton');
    fireEvent.change(thresholdInput, { target: { value: '10' } });
    expect(condProps.onUpdateConfig).toHaveBeenCalledWith({ threshold: 10 });
    expect(screen.queryByPlaceholderText('例如 anime')).not.toBeInTheDocument();

    // condition with payload_contains keyword
    rerender(
      <NodeKindConfigEditor
        {...condProps}
        selectedNode={makeNode('condition', { rule: 'payload_contains', keyword: '' })}
      />
    );
    expect(screen.queryByRole('spinbutton')).not.toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText('例如 anime'), { target: { value: '4k' } });
    expect(condProps.onUpdateConfig).toHaveBeenCalledWith({ keyword: '4k' });
    unmount();

    // delay
    const { props: delayProps } = renderEditor(makeNode('delay', { seconds: 5 }));
    fireEvent.change(screen.getByRole('spinbutton'), { target: { value: '15' } });
    expect(delayProps.onUpdateConfig).toHaveBeenCalledWith({ seconds: 15 });

    // Select rule change
    await user.click(screen.getByRole('spinbutton'));
  });

  it('edits drive_dedupe and task_sync configs including conditional duplicate_policy', async () => {
    const user = userEvent.setup();

    // drive_dedupe
    const { props: dedupeProps, unmount } = renderEditor(
      makeNode('drive_dedupe', { drive_id: 'drv-1', size_mismatch_policy: 'keep_largest' })
    );
    fireEvent.change(screen.getByPlaceholderText('例如 /_strmflow_e2e_test'), {
      target: { value: '/Movies' },
    });
    expect(dedupeProps.onUpdateConfig).toHaveBeenCalledWith({ path_prefix: '/Movies' });
    await user.click(screen.getByRole('switch', { name: '仅预览 (Dry-Run)' }));
    expect(dedupeProps.onUpdateConfig).toHaveBeenCalledWith({ dry_run: false });
    unmount();

    // task_sync (full_tree shows duplicate_policy; incremental_api hides it)
    const { props: syncProps, rerender } = renderEditor(
      makeNode('task_sync', { task_id: 'task-1', mode: 'full_tree', duplicate_policy: 'skip' })
    );
    expect(screen.getByText('重名目录 / 文件冲突策略')).toBeInTheDocument();
    await user.selectOptions(
      screen.getByDisplayValue('跳过重名冲突（推荐，避免坏 STRM）'),
      'force_generate'
    );
    expect(syncProps.onUpdateConfig).toHaveBeenCalledWith({ duplicate_policy: 'force_generate' });

    rerender(
      <NodeKindConfigEditor
        {...syncProps}
        selectedNode={makeNode('task_sync', { task_id: 'task-1', mode: 'incremental_api' })}
      />
    );
    expect(screen.queryByText('重名目录 / 文件冲突策略')).not.toBeInTheDocument();
  });

  it('edits rclone_refresh, emby_refresh, notify_message, http_request and returns null for trigger_manual', async () => {
    const user = userEvent.setup();

    // rclone_refresh
    const { props: rcloneProps, unmount: unmountRclone } = renderEditor(
      makeNode('rclone_refresh', { path: '' })
    );
    fireEvent.change(
      screen.getByPlaceholderText('留空 = 全盘刷新，或填 /pilipili2/pilipili/动漫'),
      {
        target: { value: '/Movies' },
      }
    );
    expect(rcloneProps.onUpdateConfig).toHaveBeenCalledWith({ path: '/Movies' });
    unmountRclone();

    // emby_refresh
    const { props: embyProps, unmount: unmountEmby } = renderEditor(
      makeNode('emby_refresh', { server_id: '', target_path: '' })
    );
    await user.selectOptions(screen.getByRole('combobox'), 'emby-1');
    expect(embyProps.onUpdateConfig).toHaveBeenCalledWith({ server_id: 'emby-1' });
    await user.click(screen.getByRole('switch', { name: '覆盖元数据' }));
    expect(embyProps.onUpdateConfig).toHaveBeenCalledWith({ replace_all_metadata: true });
    unmountEmby();

    // notify_message
    const { props: notifyProps, unmount: unmountNotify } = renderEditor(
      makeNode('notify_message', { title: 'Old Title', body: 'Old Body' })
    );
    fireEvent.change(screen.getByDisplayValue('Old Title'), { target: { value: 'New Title' } });
    expect(notifyProps.onUpdateConfig).toHaveBeenCalledWith({ title: 'New Title' });
    fireEvent.change(screen.getByDisplayValue('Old Body'), { target: { value: 'New Body' } });
    expect(notifyProps.onUpdateConfig).toHaveBeenCalledWith({ body: 'New Body' });
    unmountNotify();

    // http_request
    const { props: httpProps, unmount: unmountHttp } = renderEditor(
      makeNode('http_request', { method: 'POST', url: '', body: '{}' })
    );
    await user.selectOptions(screen.getByRole('combobox'), 'PUT');
    expect(httpProps.onUpdateConfig).toHaveBeenCalledWith({ method: 'PUT' });
    fireEvent.change(screen.getByPlaceholderText('https://example.com/hook'), {
      target: { value: 'https://hooks.local/run' },
    });
    expect(httpProps.onUpdateConfig).toHaveBeenCalledWith({ url: 'https://hooks.local/run' });
    unmountHttp();

    // trigger_manual returns null
    const { container } = renderEditor(makeNode('trigger_manual'));
    expect(container.firstChild).toBeNull();
  });
});
