import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { LoginGate } from './LoginGate';

describe('LoginGate', () => {
  it('renders accessible landmark, heading, labeled inputs, and passes axe audit', async () => {
    const onLoginSuccess = vi.fn().mockResolvedValue(undefined);
    const { container } = render(<LoginGate onLoginSuccess={onLoginSuccess} />);

    const main = screen.getByRole('main');
    const heading = screen.getByRole('heading', { level: 1, name: 'StrmFlow 登录' });
    expect(main).toContainElement(heading);

    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');
    expect(userInput).toHaveValue('admin');
    expect(userInput).toHaveAttribute('autocomplete', 'username');
    expect(userInput).toHaveAttribute('aria-invalid', 'false');
    expect(userInput).not.toHaveAttribute('aria-describedby');

    expect(passInput).toHaveValue('');
    expect(passInput).toHaveAttribute('type', 'password');
    expect(passInput).toHaveAttribute('autocomplete', 'current-password');
    expect(passInput).toHaveAttribute('aria-invalid', 'false');
    expect(passInput).not.toHaveAttribute('aria-describedby');

    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登录' })).toHaveAttribute('type', 'submit');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('submits credentials, clears password on success, and invokes onLoginSuccess after API resolves', async () => {
    const user = userEvent.setup();
    const onLoginSuccess = vi.fn().mockResolvedValue(undefined);

    let resolveLogin!: (value: { ok: boolean }) => void;
    const pendingLogin = new Promise<{ ok: boolean }>((resolve) => {
      resolveLogin = resolve;
    });

    const calls = installFetchRouter({
      'POST /api/auth/login': () => pendingLogin,
    });

    render(<LoginGate onLoginSuccess={onLoginSuccess} />);

    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');

    await user.clear(userInput);
    await user.type(userInput, 'operator');
    await user.type(passInput, 's3cr3t{Enter}');

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/auth/login',
      body: { username: 'operator', password: 's3cr3t' },
    });

    // While login request is pending, onLoginSuccess has not been called yet
    expect(onLoginSuccess).not.toHaveBeenCalled();

    resolveLogin({ ok: true });

    await waitFor(() => {
      expect(onLoginSuccess).toHaveBeenCalledTimes(1);
    });
    expect(passInput).toHaveValue('');
  });

  it('displays server error alert, binds inputs via aria-invalid and aria-describedby, and clears error on retry', async () => {
    const user = userEvent.setup();
    const onLoginSuccess = vi.fn().mockResolvedValue(undefined);
    let mode: 'server-error' | 'empty-error' | 'ok' = 'server-error';

    installFetchRouter({
      'POST /api/auth/login': () => {
        if (mode === 'server-error') {
          return jsonResponse({ error: '用户名或密码错误' }, 400);
        }
        if (mode === 'empty-error') {
          return jsonResponse({ error: '' }, 500);
        }
        return { ok: true };
      },
    });

    const { container } = render(<LoginGate onLoginSuccess={onLoginSuccess} />);
    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');
    const submitBtn = screen.getByRole('button', { name: '登录' });

    // Server-provided error message
    await user.type(passInput, 'wrong');
    await user.click(submitBtn);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('用户名或密码错误');
    expect(alert.id).toBeTruthy();
    expect(userInput).toHaveAttribute('aria-invalid', 'true');
    expect(passInput).toHaveAttribute('aria-invalid', 'true');
    expect(userInput).toHaveAttribute('aria-describedby', alert.id);
    expect(passInput).toHaveAttribute('aria-describedby', alert.id);
    expect(onLoginSuccess).not.toHaveBeenCalled();

    const errorStateAxe = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(errorStateAxe.violations).toEqual([]);

    // Fallback error message when response body has no detail
    mode = 'empty-error';
    await user.click(submitBtn);
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('HTTP 500');
    });

    // Successful retry clears alert and resets aria-invalid / aria-describedby
    mode = 'ok';
    await user.clear(passInput);
    await user.type(passInput, 'valid-pass');
    await user.click(submitBtn);

    await waitFor(() => {
      expect(onLoginSuccess).toHaveBeenCalledTimes(1);
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(userInput).toHaveAttribute('aria-invalid', 'false');
    expect(passInput).toHaveAttribute('aria-invalid', 'false');
    expect(userInput).not.toHaveAttribute('aria-describedby');
    expect(passInput).not.toHaveAttribute('aria-describedby');
  });

  it('disables inputs and submit button, displays 登录中..., blocks duplicate submits, and re-enables on failure', async () => {
    const user = userEvent.setup();
    const onLoginSuccess = vi.fn().mockResolvedValue(undefined);
    let rejectLogin!: (reason?: unknown) => void;

    const calls = installFetchRouter({
      'POST /api/auth/login': () =>
        new Promise<never>((_resolve, reject) => {
          rejectLogin = reject;
        }),
    });

    render(<LoginGate onLoginSuccess={onLoginSuccess} />);

    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');
    const submitBtn = screen.getByRole('button', { name: '登录' });

    await user.type(passInput, 'secret');
    await user.click(submitBtn);

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(submitBtn).toBeDisabled();
    expect(submitBtn).toHaveAttribute('aria-busy', 'true');
    expect(submitBtn).toHaveTextContent('登录中...');
    expect(userInput).toBeDisabled();
    expect(passInput).toBeDisabled();

    await user.click(submitBtn);
    fireEvent.submit(submitBtn.closest('form')!);
    expect(calls).toHaveLength(1);

    rejectLogin(new Error('网络错误'));

    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('网络错误');
    });
    expect(submitBtn).toBeEnabled();
    expect(submitBtn).toHaveAttribute('aria-busy', 'false');
    expect(submitBtn).toHaveTextContent('登录');
    expect(userInput).toBeEnabled();
    expect(passInput).toBeEnabled();
  });

  it('keeps the submit button disabled until both login and onLoginSuccess complete', async () => {
    const user = userEvent.setup();

    let resolveLogin!: (value: { ok: boolean }) => void;
    const pendingLogin = new Promise<{ ok: boolean }>((resolve) => {
      resolveLogin = resolve;
    });
    let resolveBootstrap!: () => void;
    const onLoginSuccess = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveBootstrap = resolve;
        })
    );

    const calls = installFetchRouter({
      'POST /api/auth/login': () => pendingLogin,
    });

    render(<LoginGate onLoginSuccess={onLoginSuccess} />);

    await user.type(screen.getByLabelText('密码'), 'secret-pass');
    const submitBtn = screen.getByRole('button', { name: '登录' });
    await user.click(submitBtn);

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(screen.getByRole('button', { name: '登录中...' })).toBeDisabled();

    resolveLogin({ ok: true });
    await waitFor(() => {
      expect(onLoginSuccess).toHaveBeenCalledTimes(1);
    });
    expect(screen.getByRole('button', { name: '登录中...' })).toBeDisabled();

    resolveBootstrap();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '登录' })).toBeEnabled();
    });
  });

  it('restores focus to password or username input on login failure and marks fields aria-required', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/auth/login': () => jsonResponse({ error: '凭据无效' }, 400),
    });

    render(<LoginGate onLoginSuccess={vi.fn().mockResolvedValue(undefined)} />);

    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');
    expect(userInput).toHaveAttribute('aria-required', 'true');
    expect(passInput).toHaveAttribute('aria-required', 'true');

    await user.type(passInput, 'bad-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('凭据无效');
    expect(passInput).toHaveFocus();

    // When username is blank, focus returns to username input on error.
    await user.clear(userInput);
    await user.click(screen.getByRole('button', { name: '登录' }));
    await waitFor(() => {
      expect(userInput).toHaveFocus();
    });
  });
});
