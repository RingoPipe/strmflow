import { useState } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { FormRow } from './FormControls';
import { SecretInput } from './SecretInput';

function ControlledSecret({ initial = '' }: { initial?: string }) {
  const [value, setValue] = useState(initial);
  return (
    <FormRow label="API 密钥" required extra="用于接口鉴权的访问令牌">
      <SecretInput value={value} onChange={setValue} placeholder="输入密钥" />
    </FormRow>
  );
}

describe('SecretInput', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('starts masked, toggles mask/reveal with aria-pressed, and wires FormRow accessibility attributes', async () => {
    const user = userEvent.setup();
    const { container } = render(<ControlledSecret initial="my-secret-token" />);

    const input = screen.getByLabelText(/^API 密钥/);
    expect(input).toHaveAttribute('type', 'password');
    expect(input).toHaveAttribute('aria-required', 'true');
    expect(input).toHaveAccessibleDescription('用于接口鉴权的访问令牌');

    const toggleBtn = screen.getByRole('button', { name: '显示' });
    expect(toggleBtn).toHaveAttribute('aria-pressed', 'false');

    await user.click(toggleBtn);
    expect(input).toHaveAttribute('type', 'text');
    expect(screen.getByRole('button', { name: '隐藏' })).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('button', { name: '隐藏' }));
    expect(input).toHaveAttribute('type', 'password');
    expect(screen.getByRole('button', { name: '显示' })).toHaveAttribute('aria-pressed', 'false');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('hides copy and clear buttons when empty and supports typing and clearing', async () => {
    const user = userEvent.setup();
    render(<ControlledSecret initial="" />);

    expect(screen.queryByRole('button', { name: '复制' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '清空' })).not.toBeInTheDocument();

    const input = screen.getByLabelText(/^API 密钥/);
    await user.type(input, 'tok_123');
    expect(input).toHaveValue('tok_123');
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '清空' }));
    expect(input).toHaveValue('');
    expect(screen.queryByRole('button', { name: '清空' })).not.toBeInTheDocument();
  });

  it('shows copied feedback and resets after 1200ms, and shows error feedback on clipboard failure', async () => {
    vi.useFakeTimers();
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);
    const writeTextSpy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined);

    render(<SecretInput value="secret-val" onChange={vi.fn()} ariaLabel="密钥输入框" />);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(writeTextSpy).toHaveBeenCalledWith('secret-val');
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(1200);
    });
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();

    writeTextSpy.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '复制' }));
    });
    expect(screen.getByRole('button', { name: '复制失败' })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();

    document.execCommand = originalExecCommand;
  });

  it('links FormRow error via aria-invalid and aria-describedby and announces copy status via persistent live region', async () => {
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);
    const writeTextSpy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined);

    render(
      <FormRow label="API 密钥" required extra="访问令牌" error="密钥格式不正确">
        <SecretInput value="tok-123" onChange={vi.fn()} />
      </FormRow>
    );

    const input = screen.getByLabelText(/^API 密钥/);
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(input).toHaveAccessibleDescription('密钥格式不正确 访问令牌');
    expect(input.className).toContain('!border-red-500');

    const statusRegion = screen.getByRole('status');
    expect(statusRegion).toHaveClass('sr-only');
    expect(statusRegion).toHaveTextContent('');

    const copyBtn = screen.getByRole('button', { name: '复制' });
    copyBtn.focus();
    await act(async () => {
      fireEvent.click(copyBtn);
    });
    expect(screen.getByRole('status')).toHaveTextContent('已复制到剪贴板');
    expect(copyBtn).toHaveFocus();

    writeTextSpy.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      fireEvent.click(copyBtn);
    });
    const alerts = screen.getAllByRole('alert');
    expect(alerts.some((el) => el.textContent?.includes('复制失败'))).toBe(true);
    expect(copyBtn).toHaveFocus();

    document.execCommand = originalExecCommand;
  });

  it('restores focus to input on clear, hides decorative icons, and ignores stale async copy resolutions', async () => {
    const user = userEvent.setup();
    const originalExecCommand = document.execCommand;
    document.execCommand = vi.fn().mockReturnValue(false);

    let rejectFirst!: (reason?: unknown) => void;
    let resolveSecond!: () => void;
    const writeTextSpy = vi
      .spyOn(navigator.clipboard, 'writeText')
      .mockImplementationOnce(
        () =>
          new Promise<void>((_resolve, reject) => {
            rejectFirst = reject;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveSecond = resolve;
          })
      );

    render(<ControlledSecret initial="tok_race" />);

    const input = screen.getByLabelText(/^API 密钥/);
    const toggleBtn = screen.getByRole('button', { name: '显示' });
    const copyBtn = screen.getByRole('button', { name: '复制' });
    const clearBtn = screen.getByRole('button', { name: '清空' });

    expect(toggleBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    expect(clearBtn.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');

    fireEvent.click(copyBtn);
    fireEvent.click(copyBtn);

    await act(async () => {
      resolveSecond();
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    await act(async () => {
      rejectFirst(new Error('stale failure'));
      await Promise.resolve();
    });
    expect(screen.getByRole('button', { name: '已复制' })).toBeInTheDocument();

    await user.click(clearBtn);
    expect(input).toHaveValue('');
    expect(input).toHaveFocus();

    await user.type(input, 'new_tok');
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '已复制' })).not.toBeInTheDocument();

    expect(writeTextSpy).toHaveBeenCalledTimes(2);
    document.execCommand = originalExecCommand;
  });
});
