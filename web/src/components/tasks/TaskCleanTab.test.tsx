import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncTask } from '../../types/tasks';
import { makeTask } from '../../test/fixtures';
import { TaskCleanTab } from './TaskCleanTab';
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
    <TaskCleanTab
      editing={editing}
      fieldErrors={fieldErrors}
      onChange={(next) => {
        setEditing(next);
        onChangeSpy?.(next);
      }}
    />
  );
}

describe('TaskCleanTab', () => {
  it('toggles cleanup switches and shows/hides circuit breaker threshold inputs', async () => {
    const user = userEvent.setup();
    const onChangeSpy = vi.fn();

    render(
      <Harness
        initialTask={makeTask({
          enable_paired_orphan_gc: true,
          direct_folder_delete_fastpath: true,
          protect_subtitles_on_delete: false,
          clean_empty_folders: true,
          circuit_breaker_enabled: true,
          max_delete_count: 200,
          max_delete_ratio: 0.15,
        })}
        onChangeSpy={onChangeSpy}
      />
    );

    const switches = screen.getAllByRole('switch');
    expect(switches).toHaveLength(5);

    // Threshold inputs visible while circuit_breaker_enabled is true
    const maxCountInput = screen.getByLabelText(/单次删除数量上限/, { selector: 'input' });
    const maxRatioInput = screen.getByLabelText(/单次删除比例上限/, { selector: 'input' });
    expect(maxCountInput).toHaveValue(200);
    expect(maxRatioInput).toHaveValue(0.15);

    // Update threshold inputs
    await user.clear(maxCountInput);
    expect(maxCountInput).toHaveValue(200);
    await user.type(maxCountInput, '0');
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ max_delete_count: 2000 })
    );

    await user.clear(maxRatioInput);
    expect(maxRatioInput).toHaveValue(0.15);
    await user.type(maxRatioInput, '5');
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ max_delete_ratio: 0.155 })
    );

    // Toggle the first four switches
    await user.click(switches[0]);
    await user.click(switches[1]);
    await user.click(switches[2]);
    await user.click(switches[3]);

    // Toggle circuit_breaker_enabled off hides threshold inputs
    await user.click(switches[4]);
    expect(
      screen.queryByLabelText(/单次删除数量上限/, { selector: 'input' })
    ).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText(/单次删除比例上限/, { selector: 'input' })
    ).not.toBeInTheDocument();

    const lastTask = onChangeSpy.mock.calls[onChangeSpy.mock.calls.length - 1]?.[0] as SyncTask;
    expect(lastTask.enable_paired_orphan_gc).toBe(false);
    expect(lastTask.direct_folder_delete_fastpath).toBe(false);
    expect(lastTask.protect_subtitles_on_delete).toBe(true);
    expect(lastTask.clean_empty_folders).toBe(false);
    expect(lastTask.circuit_breaker_enabled).toBe(false);
  });

  it('preserves valid 0 and sub-0.01 thresholds, clamps out-of-range counts/ratios, and renders accessible inline errors', () => {
    const onChangeSpy = vi.fn();
    render(
      <Harness
        initialTask={makeTask({
          circuit_breaker_enabled: true,
          max_delete_count: 200,
          max_delete_ratio: 0.15,
        })}
        fieldErrors={{
          max_delete_count: '单次删除数量上限须为 0 ~ 1000000 之间的整数',
          max_delete_ratio: '单次删除比例上限须在 0.0 ~ 1.0 之间',
        }}
        onChangeSpy={onChangeSpy}
      />
    );

    const maxCountInput = screen.getByLabelText(/单次删除数量上限/, { selector: 'input' });
    const maxRatioInput = screen.getByLabelText(/单次删除比例上限/, { selector: 'input' });
    expect(maxCountInput).toHaveAttribute('aria-invalid', 'true');
    expect(maxRatioInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getAllByRole('alert')).toHaveLength(2);

    fireEvent.change(maxCountInput, { target: { value: '0' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_count: 0 }));

    fireEvent.change(maxCountInput, { target: { value: '-25' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_count: 0 }));

    fireEvent.change(maxCountInput, { target: { value: '12.9' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_count: 12 }));

    fireEvent.change(maxCountInput, { target: { value: '1500000' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ max_delete_count: 1_000_000 })
    );

    fireEvent.change(maxRatioInput, { target: { value: '0' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_ratio: 0 }));

    fireEvent.change(maxRatioInput, { target: { value: '0.005' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ max_delete_ratio: 0.005 })
    );

    fireEvent.change(maxRatioInput, { target: { value: '-0.5' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_ratio: 0 }));

    fireEvent.change(maxRatioInput, { target: { value: '3.5' } });
    expect(onChangeSpy).toHaveBeenLastCalledWith(expect.objectContaining({ max_delete_ratio: 1 }));
  });
});
