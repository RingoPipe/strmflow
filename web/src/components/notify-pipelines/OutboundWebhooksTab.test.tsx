import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { OutboundWebhookConfig } from '../../types/config';
import { OutboundWebhooksTab } from './OutboundWebhooksTab';

function mockMobileViewport(matches: boolean) {
  return vi.spyOn(window, 'matchMedia').mockImplementation((query: string) => ({
    matches,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  }));
}

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    id: 'wh-1',
    name: 'Emby Bridge',
    enabled: true,
    url: 'http://127.0.0.1:9000/hook',
    timeout_seconds: 30,
    secret: '',
    format: 'native_json',
    notify_unmatched: true,
    expand_folder_delete: false,
    headers: { 'X-Token': 'abc' },
    custom_body_template: '',
    path_mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('OutboundWebhooksTab', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders empty state when no outbound webhooks exist', async () => {
    const { container } = render(
      <OutboundWebhooksTab
        webhooks={[]}
        onToggleEnabled={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂无下游 Webhook')).toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders rows and invokes toggle, deep-cloned edit, and delete callbacks', async () => {
    const user = userEvent.setup();
    const onToggleEnabled = vi.fn(async () => {});
    const onEdit = vi.fn();
    const onDelete = vi.fn(async () => {});
    const webhook = makeWebhook();

    const { container } = render(
      <OutboundWebhooksTab
        webhooks={[webhook]}
        onToggleEnabled={onToggleEnabled}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.getByText('Emby Bridge')).toBeInTheDocument();
    expect(screen.getByText('http://127.0.0.1:9000/hook')).toBeInTheDocument();
    expect(screen.getByText('native_json')).toBeInTheDocument();
    expect(screen.getByText('30s')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '启用 Webhook Emby Bridge' }));
    expect(onToggleEnabled).toHaveBeenCalledWith(0, false);

    await user.click(screen.getByRole('button', { name: '编辑 / 测试' }));
    expect(onEdit).toHaveBeenCalledTimes(1);
    const [editIdx, editedWebhook] = onEdit.mock.calls[0];
    expect(editIdx).toBe(0);
    expect(editedWebhook).toEqual(webhook);
    expect(editedWebhook).not.toBe(webhook);
    expect(editedWebhook.headers).not.toBe(webhook.headers);

    await user.click(screen.getByRole('button', { name: '删除 Webhook Emby Bridge' }));
    expect(onDelete).toHaveBeenCalledWith(0);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mobile empty state when viewport is compact', async () => {
    mockMobileViewport(true);

    const { container } = render(
      <OutboundWebhooksTab
        webhooks={[]}
        onToggleEnabled={vi.fn(async () => {})}
        onEdit={vi.fn()}
        onDelete={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂无下游 Webhook')).toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders mobile cards and invokes toggle, deep-cloned edit, and delete callbacks', async () => {
    mockMobileViewport(true);
    const user = userEvent.setup();
    const onToggleEnabled = vi.fn(async () => {});
    const onEdit = vi.fn();
    const onDelete = vi.fn(async () => {});
    const webhook = makeWebhook();

    const { container } = render(
      <OutboundWebhooksTab
        webhooks={[webhook]}
        onToggleEnabled={onToggleEnabled}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(screen.getByText('Emby Bridge')).toBeInTheDocument();
    expect(screen.getByText('native_json · 超时 30s')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '启用 Webhook Emby Bridge' }));
    expect(onToggleEnabled).toHaveBeenCalledWith(0, false);

    await user.click(screen.getByRole('button', { name: '编辑 / 测试' }));
    expect(onEdit).toHaveBeenCalledTimes(1);
    const [editIdx, editedWebhook] = onEdit.mock.calls[0];
    expect(editIdx).toBe(0);
    expect(editedWebhook).toEqual(webhook);
    expect(editedWebhook).not.toBe(webhook);

    await user.click(screen.getByRole('button', { name: '删除 Webhook Emby Bridge' }));
    expect(onDelete).toHaveBeenCalledWith(0);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });
});
