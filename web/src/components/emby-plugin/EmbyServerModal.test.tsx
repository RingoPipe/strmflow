import { useState } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { EmbyServerConfig, EmbyTestResult } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { makeTask } from '../../test/fixtures';
import { EmbyServerModal } from './EmbyServerModal';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: '',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [],
    ...overrides,
  };
}

function renderModal(options?: {
  idx?: number;
  initialItem?: EmbyServerConfig;
  tasks?: SyncTask[];
  testInfo?: EmbyTestResult | null;
}) {
  const onTestConnection = vi.fn(async () => {});
  const onSave = vi.fn(async () => {});
  const onClose = vi.fn();
  const onSelectLibraryLocation = vi.fn();
  const onChangeSpy = vi.fn();

  function Harness() {
    const [item, setItem] = useState<EmbyServerConfig>(options?.initialItem ?? makeServer());
    return (
      <EmbyServerModal
        editing={{ idx: options?.idx ?? -1, item }}
        tasks={
          options?.tasks ?? [
            makeTask({ id: 't1', name: 'Movies', strm_output_dir: '/data/strm/Movies' }),
          ]
        }
        testInfo={options?.testInfo ?? null}
        onChangeItem={(next) => {
          onChangeSpy(next);
          setItem(next);
        }}
        onTestConnection={onTestConnection}
        onSave={onSave}
        onClose={onClose}
        onSelectLibraryLocation={onSelectLibraryLocation}
      />
    );
  }

  const view = render(<Harness />);
  return {
    ...view,
    onTestConnection,
    onSave,
    onClose,
    onSelectLibraryLocation,
    onChangeSpy,
  };
}

describe('EmbyServerModal', () => {
  it('renders create mode form, updates fields/switches, generates path mappings from task, and triggers footer actions', async () => {
    const user = userEvent.setup();
    const { onTestConnection, onSave, onClose } = renderModal({
      idx: -1,
      tasks: [
        makeTask({ id: 't1', name: 'Movies', strm_output_dir: '/data/strm/Movies' }),
        makeTask({ id: 't2', name: 'Shows', strm_output_dir: '/data/strm/Shows' }),
      ],
    });

    const dialog = await screen.findByRole('dialog', { name: '添加 Emby 服务器' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByPlaceholderText('请输入 Emby API Key')).toBeInTheDocument();

    // Update name and public_host
    const nameInput = within(dialog).getByLabelText(/名称/);
    await user.clear(nameInput);
    await user.type(nameInput, '客厅 Emby');
    expect(nameInput).toHaveValue('客厅 Emby');

    // Toggle auto-refresh switch
    const washSwitch = within(dialog).getByRole('switch', { name: '同名洗版' });
    expect(washSwitch).toHaveAttribute('aria-checked', 'true');
    await user.click(washSwitch);
    expect(washSwitch).toHaveAttribute('aria-checked', 'false');

    // Select second task and customize Emby dir to generate a path rule
    const taskSelect = within(dialog).getAllByRole('combobox')[1];
    await user.selectOptions(taskSelect, 't2');
    const embyDirInput = within(dialog).getByPlaceholderText('Emby 目录');
    await user.clear(embyDirInput);
    await user.type(embyDirInput, '/mnt/emby/Shows');
    await user.click(within(dialog).getByRole('button', { name: '生成规则' }));

    expect(within(dialog).getByLabelText('本地 STRM 目录 1')).toHaveValue('/data/strm/Shows');
    expect(within(dialog).getByLabelText('Emby 容器目录 1')).toHaveValue('/mnt/emby/Shows');

    await user.click(within(dialog).getByRole('button', { name: '测试连接并获取媒体库' }));
    expect(onTestConnection).toHaveBeenCalledTimes(1);

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(onSave).toHaveBeenCalledTimes(1);

    await user.click(within(dialog).getByRole('button', { name: '关闭弹窗' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('renders edit mode with optional API Key tip, hides task helper when tasks empty, displays testInfo libraries, and closes on Escape', async () => {
    const user = userEvent.setup();
    const { onSelectLibraryLocation, onClose } = renderModal({
      idx: 0,
      tasks: [],
      testInfo: {
        server_name: 'Home Emby',
        version: '4.8.10',
        operating_system: 'Linux',
        libraries: [
          { item_id: 'lib-1', name: 'Movies', locations: ['/mnt/strm/Movies', '/mnt/strm/4K'] },
        ],
      },
    });

    const dialog = await screen.findByRole('dialog', { name: '编辑 Emby 服务器' });
    expect(within(dialog).getByPlaceholderText('留空保持不变')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: '生成规则' })).not.toBeInTheDocument();

    expect(within(dialog).getByText('Home Emby · v4.8.10 (Linux)')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Movies: /mnt/strm/4K' }));
    expect(onSelectLibraryLocation).toHaveBeenCalledWith('emby-1', '/mnt/strm/4K');

    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('disables the test connection button with busy label while testing', async () => {
    render(
      <EmbyServerModal
        editing={{ idx: 0, item: makeServer() }}
        testing
        tasks={[]}
        testInfo={null}
        onChangeItem={vi.fn()}
        onTestConnection={vi.fn(async () => {})}
        onSave={vi.fn(async () => {})}
        onClose={vi.fn()}
        onSelectLibraryLocation={vi.fn()}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '编辑 Emby 服务器' });
    expect(within(dialog).getByRole('button', { name: '测试中...' })).toBeDisabled();
  });

  it('disables library jump pills and shows save-first hint for unsaved servers', async () => {
    const user = userEvent.setup();
    const { onSelectLibraryLocation } = renderModal({
      idx: -1,
      tasks: [],
      testInfo: {
        server_name: 'New Emby',
        version: '4.8.10',
        operating_system: 'Linux',
        libraries: [{ item_id: 'lib-1', name: 'Movies', locations: ['/mnt/strm/Movies'] }],
      },
    });

    const dialog = await screen.findByRole('dialog', { name: '添加 Emby 服务器' });
    expect(
      within(dialog).getByText('请先保存服务器后再点击媒体库路径跳转强制刷新')
    ).toBeInTheDocument();

    const pill = within(dialog).getByRole('button', { name: 'Movies: /mnt/strm/Movies' });
    expect(pill).toBeDisabled();
    await user.click(pill);
    expect(onSelectLibraryLocation).not.toHaveBeenCalled();
  });

  it('switches to Jellyfin dialect, updates dialog title, and disables StrmAssistant subtitle sync', async () => {
    const user = userEvent.setup();
    renderModal({ idx: -1, tasks: [] });

    const dialog = await screen.findByRole('dialog', { name: '添加 Emby 服务器' });
    const typeSelect = within(dialog).getByLabelText('服务器类型');
    await user.selectOptions(typeSelect, 'jellyfin');

    expect(await screen.findByRole('dialog', { name: '添加 Jellyfin 服务器' })).toBeInTheDocument();
    const subSwitch = within(dialog).getByRole('switch', { name: '神医单集外挂字幕' });
    expect(subSwitch).toBeDisabled();
    expect(within(dialog).getByText(/外挂字幕同步仅适用于 Emby/)).toBeInTheDocument();
  });
});
