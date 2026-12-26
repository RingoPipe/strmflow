import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { EmbyServerConfig } from '../../../types/config';
import { makeTask } from '../../../test/fixtures';
import { EmbyBasicFieldsSection } from './EmbyBasicFieldsSection';
import { EmbyPathMappingsSection } from './EmbyPathMappingsSection';
import { EmbyRefreshTriggersSection } from './EmbyRefreshTriggersSection';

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

describe('emby-server-modal sections', () => {
  it('updates host, public_host, api_key, and time_delay in EmbyBasicFieldsSection', async () => {
    const user = userEvent.setup();
    const onChangeItem = vi.fn();

    render(
      <EmbyBasicFieldsSection
        item={makeServer()}
        isEditing={false}
        fieldErrors={{}}
        onChangeItem={onChangeItem}
      />
    );

    await user.type(screen.getByPlaceholderText('http://192.168.1.10:8096'), '/');
    expect(onChangeItem).toHaveBeenCalledWith(
      expect.objectContaining({ host: 'http://127.0.0.1:8096/' })
    );

    await user.type(screen.getByPlaceholderText('https://emby.example.com'), 'h');
    expect(onChangeItem).toHaveBeenCalledWith(expect.objectContaining({ public_host: 'h' }));

    await user.type(screen.getByPlaceholderText('请输入 Emby API Key'), 'k');
    expect(onChangeItem).toHaveBeenCalledWith(expect.objectContaining({ api_key: 'k' }));

    const delayInput = screen.getByRole('spinbutton', { name: '通知延迟 (秒)' });
    await user.clear(delayInput);
    expect(onChangeItem).toHaveBeenCalledWith(expect.objectContaining({ time_delay: 0 }));
  });

  it('toggles all auto-refresh switches in EmbyRefreshTriggersSection', async () => {
    const user = userEvent.setup();
    const onChangeItem = vi.fn();

    render(<EmbyRefreshTriggersSection item={makeServer()} onChangeItem={onChangeItem} />);

    await user.click(screen.getByRole('switch', { name: 'STRM 增删' }));
    expect(onChangeItem).toHaveBeenCalledWith(expect.objectContaining({ refresh_on_strm: false }));

    await user.click(screen.getByRole('switch', { name: '元数据变更' }));
    expect(onChangeItem).toHaveBeenCalledWith(
      expect.objectContaining({ refresh_on_metadata: false })
    );

    await user.click(screen.getByRole('switch', { name: '神医单集外挂字幕' }));
    expect(onChangeItem).toHaveBeenCalledWith(
      expect.objectContaining({ sync_subtitles_via_strm_assistant: true })
    );
  });

  it('forwards PathRulesEditor changes in EmbyPathMappingsSection', async () => {
    const user = userEvent.setup();
    const onChangeItem = vi.fn();

    render(
      <EmbyPathMappingsSection
        item={makeServer({
          path_mappings: [{ from_prefix: '/data/strm', to_prefix: '/mnt/strm' }],
        })}
        tasks={[makeTask({ id: 't1', name: 'Movies', strm_output_dir: '/data/strm/Movies' })]}
        onChangeItem={onChangeItem}
      />
    );

    const fromInput = screen.getByLabelText('本地 STRM 目录 1');
    await user.type(fromInput, '/');
    expect(onChangeItem).toHaveBeenCalledWith(
      expect.objectContaining({
        path_mappings: [{ from_prefix: '/data/strm/', to_prefix: '/mnt/strm' }],
      })
    );
  });

  it('switches server type between emby and jellyfin in EmbyBasicFieldsSection', async () => {
    const user = userEvent.setup();
    const onChangeItem = vi.fn();

    const { rerender } = render(
      <EmbyBasicFieldsSection
        item={makeServer({ server_type: 'emby', sync_subtitles_via_strm_assistant: true })}
        isEditing={false}
        fieldErrors={{}}
        onChangeItem={onChangeItem}
      />
    );

    const typeSelect = screen.getByLabelText('服务器类型');
    await user.selectOptions(typeSelect, 'jellyfin');
    expect(onChangeItem).toHaveBeenCalledWith(
      expect.objectContaining({
        server_type: 'jellyfin',
        sync_subtitles_via_strm_assistant: false,
      })
    );

    rerender(
      <EmbyBasicFieldsSection
        item={makeServer({ server_type: 'jellyfin', sync_subtitles_via_strm_assistant: false })}
        isEditing={false}
        fieldErrors={{}}
        onChangeItem={onChangeItem}
      />
    );
    expect(screen.getByPlaceholderText('https://jellyfin.example.com')).toBeInTheDocument();
    await user.selectOptions(typeSelect, 'emby');
    expect(onChangeItem).toHaveBeenLastCalledWith(
      expect.objectContaining({
        server_type: 'emby',
        sync_subtitles_via_strm_assistant: false,
      })
    );
  });

  it('ignores generate rule click in EmbyPathMappingsSection when selected task no longer exists', async () => {
    const user = userEvent.setup();
    const onChangeItem = vi.fn();
    const taskA = makeTask({ id: 't1', name: 'Movies', strm_output_dir: '/data/strm/Movies' });
    const taskB = makeTask({ id: 't2', name: 'Shows', strm_output_dir: '/data/strm/Shows' });

    const { rerender } = render(
      <EmbyPathMappingsSection item={makeServer()} tasks={[taskA]} onChangeItem={onChangeItem} />
    );

    // Replace task list so initial helperTaskId ('t1') is no longer present
    rerender(
      <EmbyPathMappingsSection item={makeServer()} tasks={[taskB]} onChangeItem={onChangeItem} />
    );

    await user.click(screen.getByRole('button', { name: '生成规则' }));
    expect(onChangeItem).not.toHaveBeenCalled();
  });
});
