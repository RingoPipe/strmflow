import { useState } from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import type { ConfigArrayModalState } from '../../hooks/useConfigArrayModal';
import type { OutboundWebhookConfig } from '../../types/config';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { getToasts } from '../../stores/toastStore';
import { OutboundWebhookModal } from './OutboundWebhookModal';

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    id: 'wh-1',
    name: 'Emby Hook',
    enabled: true,
    url: 'http://127.0.0.1:9000/hook',
    timeout_seconds: 30,
    secret: '',
    format: 'native_json',
    notify_unmatched: true,
    expand_folder_delete: false,
    headers: {},
    custom_body_template: '{"path":"{{FILE_PATH}}"}',
    path_mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('OutboundWebhookModal', () => {
  it('supports create mode editing, custom template variable insertion, headers/rules editing, and simulate push', async () => {
    const user = userEvent.setup();
    let failPush = false;
    const calls = installFetchRouter({
      'POST /api/test/outbound-webhook': () =>
        failPush
          ? jsonResponse({ error: '连接超时' }, 504)
          : { results: ['200 OK (10ms)', 'HMAC verified'] },
    });
    const onSave = vi.fn();
    let latest: ConfigArrayModalState<OutboundWebhookConfig> | null = null;

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<OutboundWebhookConfig>>({
        idx: -1,
        item: makeWebhook({ name: '', url: '' }),
      });
      latest = editing;
      return (
        <OutboundWebhookModal
          editing={editing}
          onChange={setEditing}
          onSave={onSave}
          onClose={vi.fn()}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '添加下游 Webhook' });
    expect(within(dialog).queryByLabelText('Body 模板')).not.toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: '清除密钥' })).not.toBeInTheDocument();

    await user.type(within(dialog).getByLabelText(/名称/), 'Jellyfin Hook');
    await user.type(within(dialog).getByLabelText(/接收 URL/), 'http://127.0.0.1:8096/hook');

    // Switch format to custom_template and insert variable
    await user.selectOptions(within(dialog).getByLabelText('报文格式'), 'custom_template');
    expect(within(dialog).getByLabelText('Body 模板')).toBeInTheDocument();
    const actionChip = within(dialog).getByRole('button', { name: '{{ACTION}}' });
    expect(actionChip).toHaveClass('inline-flex', 'items-center', 'min-h-6', 'min-w-6');
    await user.click(actionChip);
    expect(latest!.item.custom_body_template).toContain('{{ACTION}}');

    // Edit timeout and behavior switches
    const timeoutInput = within(dialog).getByLabelText('超时 (秒)');
    fireEvent.change(timeoutInput, { target: { value: '45' } });
    await user.click(within(dialog).getByRole('switch', { name: '未匹配规则仍发送' }));
    await user.click(within(dialog).getByRole('switch', { name: '目录删除展开为单文件' }));

    // Add a custom header
    await user.click(within(dialog).getByRole('button', { name: /添加请求头/ }));
    await user.type(within(dialog).getByLabelText('Header 值 1'), 'secret-val');

    expect(latest!.item).toMatchObject({
      name: 'Jellyfin Hook',
      url: 'http://127.0.0.1:8096/hook',
      format: 'custom_template',
      timeout_seconds: 45,
      notify_unmatched: false,
      expand_folder_delete: true,
      headers: { 'X-Header-1': 'secret-val' },
    });

    // Simulate push test with delete action
    const selects = within(dialog).getAllByRole('combobox');
    const actionSelect = selects[selects.length - 1];
    await user.selectOptions(actionSelect, 'delete');

    await user.click(within(dialog).getByRole('button', { name: '发送' }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].body.action).toBe('delete');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '200 OK (10ms) | HMAC verified' })
    );

    // Simulate push error feedback
    failPush = true;
    await user.click(within(dialog).getByRole('button', { name: '发送' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '连接超时' })
      );
    });

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it('supports edit mode clear_secret toggle and resets clear_secret when typing a new secret', async () => {
    const user = userEvent.setup();
    let latest: ConfigArrayModalState<OutboundWebhookConfig> | null = null;

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<OutboundWebhookConfig>>({
        idx: 0,
        item: makeWebhook(),
      });
      latest = editing;
      return (
        <OutboundWebhookModal
          editing={editing}
          onChange={setEditing}
          onSave={vi.fn()}
          onClose={vi.fn()}
        />
      );
    }

    render(<Harness />);

    const dialog = screen.getByRole('dialog', { name: '编辑下游 Webhook' });
    const secretInput = within(dialog).getByPlaceholderText('留空保持不变');
    expect(secretInput).toHaveAttribute('type', 'password');

    const clearBtn = within(dialog).getByRole('button', { name: '清除密钥' });
    expect(clearBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(clearBtn);
    const cancelClearBtn = within(dialog).getByRole('button', { name: '取消清除' });
    expect(cancelClearBtn).toBeInTheDocument();
    expect(cancelClearBtn).toHaveAttribute('aria-pressed', 'true');
    expect(latest!.item.clear_secret).toBe(true);

    await user.type(secretInput, 'new-hmac-secret');
    expect(latest!.item.secret).toBe('new-hmac-secret');
    expect(latest!.item.clear_secret).toBe(false);
    expect(within(dialog).getByRole('button', { name: '清除密钥' })).toBeInTheDocument();
  });

  it('edits custom body template, regex rules, and path mapping rules', async () => {
    const user = userEvent.setup();
    let latest: ConfigArrayModalState<OutboundWebhookConfig> | null = null;

    function Harness() {
      const [editing, setEditing] = useState<ConfigArrayModalState<OutboundWebhookConfig>>({
        idx: -1,
        item: makeWebhook({
          format: 'custom_template',
          custom_body_template: '',
        }),
      });
      latest = editing;
      return (
        <OutboundWebhookModal
          editing={editing}
          onChange={setEditing}
          onSave={vi.fn()}
          onClose={vi.fn()}
        />
      );
    }

    render(<Harness />);
    const dialog = screen.getByRole('dialog', { name: '添加下游 Webhook' });

    const bodyInput = within(dialog).getByLabelText('Body 模板');
    await user.type(bodyInput, '{{"a":1}');
    expect(latest!.item.custom_body_template).toBe('{"a":1}');

    await user.click(within(dialog).getByRole('button', { name: /添加正则规则/ }));
    expect(latest!.item.regex_mappings).toHaveLength(1);

    await user.click(within(dialog).getByRole('button', { name: /添加前缀映射/ }));
    expect(latest!.item.path_mappings).toHaveLength(1);
  });

  it('prevents simulate push double-submit, locks modal footer while testing, suppresses stale unmount toasts, and passes axe', async () => {
    const user = userEvent.setup();
    let resolveTest!: (val: { results: string[] }) => void;
    const testSpy = vi.spyOn(integrationsApi, 'testOutboundWebhook').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveTest = resolve;
        })
    );

    const { container, unmount } = render(
      <OutboundWebhookModal
        editing={{ idx: 0, item: makeWebhook() }}
        onChange={vi.fn()}
        onSave={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑下游 Webhook' });
    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    const sendBtn = within(dialog).getByRole('button', { name: '发送' });
    await user.click(sendBtn);

    expect(testSpy).toHaveBeenCalledTimes(1);
    const busyBtn = within(dialog).getByRole('button', { name: '发送中...' });
    expect(busyBtn).toBeDisabled();
    expect(busyBtn).toHaveAttribute('aria-busy', 'true');
    expect(within(dialog).getByRole('button', { name: '保存' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '取消' })).toBeDisabled();

    // Unmount while request is in flight; stale toast must not be emitted
    const toastsBefore = getToasts().length;
    unmount();

    resolveTest({ results: ['STALE 200 OK'] });
    await Promise.resolve();
    expect(getToasts().slice(toastsBefore)).not.toContainEqual(
      expect.objectContaining({ text: 'STALE 200 OK' })
    );

    testSpy.mockRestore();
  });

  it('blocks simulate push on invalid URL, handles malformed response, sanitizes redacted secrets, and wires aria-invalid', async () => {
    const user = userEvent.setup();
    const testSpy = vi
      .spyOn(integrationsApi, 'testOutboundWebhook')
      .mockResolvedValueOnce({} as unknown as { results: string[] });

    const { rerender } = render(
      <OutboundWebhookModal
        editing={{
          idx: 0,
          item: makeWebhook({
            url: 'javascript:alert(1)',
            format: 'custom_template',
            custom_body_template: 'bad\u0000tpl',
          }),
        }}
        fieldErrors={{
          url: '仅支持 http:// 或 https:// 协议的 URL',
          custom_body_template: '模板内容不能包含空字节控制字符',
        }}
        onChange={vi.fn()}
        onSave={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog', { name: '编辑下游 Webhook' });
    const urlInput = within(dialog).getByLabelText(/接收 URL/);
    expect(urlInput).toHaveAttribute('aria-invalid', 'true');
    expect(urlInput).toHaveAttribute('aria-describedby');

    const bodyInput = within(dialog).getByLabelText('Body 模板');
    expect(bodyInput).toHaveAttribute('aria-invalid', 'true');
    expect(bodyInput).toHaveAttribute('aria-describedby');

    // Preflight validation blocks invalid URL before hitting the API and renders an alert live region
    await user.click(within(dialog).getByRole('button', { name: '发送' }));
    expect(testSpy).not.toHaveBeenCalled();
    expect(
      within(dialog)
        .getAllByRole('alert')
        .some((el) => el.textContent?.includes('http://'))
    ).toBe(true);

    // Valid URL with empty custom_body_template and redacted secret/header passes preflight, sanitizes secrets, and handles malformed response
    rerender(
      <OutboundWebhookModal
        editing={{
          idx: 0,
          item: makeWebhook({
            url: 'https://example.com/hook',
            format: 'custom_template',
            custom_body_template: '',
            secret: '[REDACTED]',
            headers: { Authorization: '[REDACTED]', 'X-App': 'strmflow' },
          }),
        }}
        onChange={vi.fn()}
        onSave={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await user.click(within(dialog).getByRole('button', { name: '发送' }));
    await waitFor(() => {
      expect(testSpy).toHaveBeenCalledTimes(1);
    });
    const sentHook = testSpy.mock.calls[0][0];
    expect(sentHook.secret).toBe('');
    expect(sentHook.headers).toEqual({ Authorization: '', 'X-App': 'strmflow' });
    expect(within(dialog).getByRole('alert')).toHaveTextContent('服务端返回了异常的测试响应');

    testSpy.mockRestore();
  });
});
