import { useRef, useState } from 'react';
import { act, render, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { focusFirstInvalidControl, useFieldErrors } from './useFieldErrors';

function ValidationHarness({ onValidSubmit }: { onValidSubmit: () => void }) {
  const formRef = useRef<HTMLFormElement | null>(null);
  const [name, setName] = useState('');
  const [path, setPath] = useState('');
  const { errors, validate, clearError, clearAll, pruneChanged } = useFieldErrors<'name' | 'path'>(
    formRef
  );

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const ok = validate(() => ({
      name: !name.trim() ? '请填写名称' : undefined,
      path: !path.trim() ? '请填写路径' : undefined,
    }));
    if (!ok) return;
    onValidSubmit();
  };

  return (
    <form ref={formRef} noValidate onSubmit={handleSubmit}>
      <label htmlFor="field-name">名称</label>
      <input
        id="field-name"
        value={name}
        aria-invalid={errors.name ? true : undefined}
        onChange={(e) => {
          setName(e.target.value);
          clearError('name');
        }}
      />
      {errors.name && <p role="alert">{errors.name}</p>}

      <label htmlFor="field-path">路径</label>
      <input
        id="field-path"
        value={path}
        aria-invalid={errors.path ? true : undefined}
        onChange={(e) => {
          const next = e.target.value;
          pruneChanged({ name, path }, { name, path: next });
          setPath(next);
        }}
      />
      {errors.path && <p role="alert">{errors.path}</p>}

      <button type="submit">提交</button>
      <button type="button" onClick={clearAll}>
        清空错误
      </button>
    </form>
  );
}

describe('useFieldErrors', () => {
  it('validates fields, focuses first invalid control once on failed submit, and prunes on edit', async () => {
    const user = userEvent.setup();
    const onValidSubmit = vi.fn();

    render(<ValidationHarness onValidSubmit={onValidSubmit} />);

    const nameInput = screen.getByLabelText('名称');
    const pathInput = screen.getByLabelText('路径');
    const submitBtn = screen.getByRole('button', { name: '提交' });

    await user.click(submitBtn);
    expect(onValidSubmit).not.toHaveBeenCalled();
    expect(nameInput).toHaveAttribute('aria-invalid', 'true');
    expect(pathInput).toHaveAttribute('aria-invalid', 'true');
    expect(document.activeElement).toBe(nameInput);
    expect(screen.getAllByRole('alert')).toHaveLength(2);

    // Typing into name prunes its error without stealing focus away from the user
    await user.type(nameInput, 'Movies');
    expect(nameInput).not.toHaveAttribute('aria-invalid', 'true');
    expect(screen.queryByText('请填写名称')).not.toBeInTheDocument();
    expect(document.activeElement).toBe(nameInput);

    // Second failed submit moves focus to remaining invalid path input
    await user.click(submitBtn);
    expect(onValidSubmit).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(pathInput);

    // pruneChanged clears path error when path changes
    await user.type(pathInput, '/media/movies');
    expect(pathInput).not.toHaveAttribute('aria-invalid', 'true');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    await user.click(submitBtn);
    expect(onValidSubmit).toHaveBeenCalledTimes(1);
  });

  it('clears all errors via clearAll', async () => {
    const user = userEvent.setup();
    render(<ValidationHarness onValidSubmit={vi.fn()} />);

    await user.click(screen.getByRole('button', { name: '提交' }));
    expect(screen.getAllByRole('alert')).toHaveLength(2);

    await user.click(screen.getByRole('button', { name: '清空错误' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('supports setErrors, plain-object validate, clearErrors, and no-op branches', () => {
    const { result } = renderHook(() => useFieldErrors<'a' | 'b' | 'c'>());

    expect(result.current.hasErrors).toBe(false);

    // No-op calls when empty
    act(() => {
      result.current.clearAll();
      result.current.clearError('a');
      result.current.clearErrors();
      result.current.pruneChanged({ a: 1 }, { a: 2 });
    });
    expect(result.current.errors).toEqual({});

    // setErrors normalizes empty/null/false values out
    act(() => {
      const normalized = result.current.setErrors({ a: 'err-a', b: '', c: false }, { focus: true });
      expect(normalized).toEqual({ a: 'err-a' });
    });
    expect(result.current.hasErrors).toBe(true);
    expect(result.current.errors).toEqual({ a: 'err-a' });

    // validate accepts a plain object directly
    let ok = true;
    act(() => {
      ok = result.current.validate({ a: 'err-a', b: 'err-b', c: 'err-c' });
    });
    expect(ok).toBe(false);
    expect(result.current.errors).toEqual({ a: 'err-a', b: 'err-b', c: 'err-c' });

    // pruneChanged keeps unchanged keys and returns prev when nothing changed
    act(() => {
      result.current.pruneChanged({ a: 1, b: 2, c: 3 }, { a: 1, b: 2, c: 3 });
    });
    expect(result.current.errors).toEqual({ a: 'err-a', b: 'err-b', c: 'err-c' });

    act(() => {
      result.current.pruneChanged({ a: 1, b: 2, c: 3 }, { a: 99, b: 2, c: 3 });
    });
    expect(result.current.errors).toEqual({ b: 'err-b', c: 'err-c' });

    // clearErrors clears multiple keys and ignores absent keys
    act(() => {
      result.current.clearErrors('a');
    });
    expect(result.current.errors).toEqual({ b: 'err-b', c: 'err-c' });

    act(() => {
      result.current.clearErrors('b', 'c');
    });
    expect(result.current.errors).toEqual({});
    expect(result.current.hasErrors).toBe(false);
  });

  it('focusFirstInvalidControl skips disabled inputs, prefers open dialog, and returns false when none match', () => {
    expect(focusFirstInvalidControl()).toBe(false);

    render(
      <div>
        <input aria-label="page-invalid" aria-invalid="true" />
        <div role="dialog">
          <input aria-label="disabled-invalid" aria-invalid="true" disabled />
          <input aria-label="dialog-invalid" aria-invalid="true" />
        </div>
      </div>
    );

    expect(focusFirstInvalidControl()).toBe(true);
    expect(document.activeElement).toBe(screen.getByLabelText('dialog-invalid'));
  });
});
