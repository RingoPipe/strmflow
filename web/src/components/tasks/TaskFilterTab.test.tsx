import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeTask } from '../../test/fixtures';
import { TaskFilterTab } from './TaskFilterTab';
import type { TaskFieldErrors } from './taskValidation';

function Harness({
  initialTask,
  fieldErrors,
  onChangeSpy,
}: {
  initialTask: SyncTask;
  fieldErrors?: TaskFieldErrors;
  onChangeSpy?: (next: SyncTask) => void;
}) {
  const [editing, setEditing] = useState(initialTask);

  return (
    <TaskFilterTab
      editing={editing}
      fieldErrors={fieldErrors}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
    />
  );
}

describe('TaskFilterTab', () => {
  it('updates extensions, minimum video size, exclude keywords, and filter switches', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          strm_exts: '.mkv;.mp4',
          min_video_size_mb: 10,
          exclude_keywords: 'sample',
          skip_bdmv_fragments: true,
          force_overwrite_strm: false,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const extsInput = screen.getByLabelText(/视频扩展名/, { selector: 'input' });
    await user.clear(extsInput);
    await user.type(extsInput, '.mkv;.ts');
    expect(extsInput).toHaveValue('.mkv;.ts');

    const minSizeInput = screen.getByLabelText(/最小文件体积/, { selector: 'input' });
    await user.clear(minSizeInput);
    expect(minSizeInput).toHaveValue(0);
    await user.type(minSizeInput, '50');
    expect(minSizeInput).toHaveValue(50);

    const keywordsInput = screen.getByLabelText(/排除关键词/, { selector: 'input' });
    await user.clear(keywordsInput);
    await user.type(keywordsInput, 'sample;trailer');
    expect(keywordsInput).toHaveValue('sample;trailer');

    const bdmvSwitch = screen.getByRole('switch', { name: '跳过 BDMV/VIDEO_TS 原盘碎片' });
    const overwriteSwitch = screen.getByRole('switch', { name: '强制重写已有 STRM' });
    expect(bdmvSwitch).toHaveAttribute('aria-checked', 'true');
    expect(overwriteSwitch).toHaveAttribute('aria-checked', 'false');

    await user.click(bdmvSwitch);
    await user.click(overwriteSwitch);

    expect(bdmvSwitch).toHaveAttribute('aria-checked', 'false');
    expect(overwriteSwitch).toHaveAttribute('aria-checked', 'true');

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.strm_exts).toBe('.mkv;.ts');
    expect(lastTask.min_video_size_mb).toBe(50);
    expect(lastTask.exclude_keywords).toBe('sample;trailer');
    expect(lastTask.skip_bdmv_fragments).toBe(false);
    expect(lastTask.force_overwrite_strm).toBe(true);
  });

  it('clamps negative min_video_size_mb and renders inline validation errors', () => {
    const onChangeSpy = vi.fn();
    render(
      <Harness
        initialTask={makeTask({ min_video_size_mb: 10 })}
        fieldErrors={{ min_video_size_mb: '最小文件体积不能小于 0' }}
        onChangeSpy={onChangeSpy}
      />
    );

    const minSizeInput = screen.getByLabelText(/最小文件体积/, { selector: 'input' });
    expect(minSizeInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('最小文件体积不能小于 0');

    fireEvent.change(minSizeInput, { target: { value: '-20' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ min_video_size_mb: 0 }));
  });
});
