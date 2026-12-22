import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeTask } from '../../test/fixtures';
import { TaskStrmTab } from './TaskStrmTab';

function Harness({
  initialTask,
  onChangeSpy,
}: {
  initialTask: SyncTask;
  onChangeSpy?: (next: SyncTask) => void;
}) {
  const [editing, setEditing] = useState(initialTask);

  return (
    <TaskStrmTab
      editing={editing}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
    />
  );
}

describe('TaskStrmTab', () => {
  it('updates cloud link fields and reflects changes in the STRM preview', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          strm_mode: 'cloud',
          cloud_link_type: 'cd2',
          cloud_base_url: 'http://127.0.0.1:19798',
          cloud_url_suffix: '',
          strm_strip_prefix: '',
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    // Initial CD2 preview
    expect(
      screen.getByText(/http:\/\/127\.0\.0\.1:19798\/static\/http\/127\.0\.0\.1:19798\/False\//)
    ).toBeInTheDocument();

    // Switch to Alist protocol and change base URL + suffix
    await user.selectOptions(screen.getByLabelText(/直链协议类型/), 'alist');
    const baseUrlInput = screen.getByLabelText(/服务地址/);
    await user.clear(baseUrlInput);
    await user.type(baseUrlInput, 'https://alist.example.com');

    const suffixInput = screen.getByLabelText(/附加路径或参数/);
    await user.type(suffixInput, '/p/openlist');

    const stripInput = screen.getByLabelText(/剥离网盘前缀/, { selector: 'input' });
    await user.type(stripInput, '/gd');

    expect(
      screen.getByText('https://alist.example.com/p/openlist/Movies/Show/Season%201/S01E01.mkv')
    ).toBeInTheDocument();

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.cloud_link_type).toBe('alist');
    expect(lastTask.cloud_base_url).toBe('https://alist.example.com');
    expect(lastTask.cloud_url_suffix).toBe('/p/openlist');
    expect(lastTask.strm_strip_prefix).toBe('/gd');
  });

  it('hides cloud-only fields and previews local mount path when switched to local mode', async () => {
    const user = userEvent.setup();

    render(
      <Harness
        initialTask={makeTask({
          strm_mode: 'cloud',
          local_mount_root: '/mnt/rclone/movies',
          folder_mappings: [],
        })}
      />
    );

    expect(screen.getByLabelText(/直链协议类型/)).toBeInTheDocument();
    expect(screen.getByLabelText(/服务地址/)).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText(/内容生成模式/), 'local');

    expect(screen.queryByLabelText(/直链协议类型/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/服务地址/)).not.toBeInTheDocument();
    expect(screen.getByText('/mnt/rclone/movies/Show/Season 1/S01E01.mkv')).toBeInTheDocument();
  });
});
