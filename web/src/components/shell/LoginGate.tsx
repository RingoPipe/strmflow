import type React from 'react';
import { memo, useId, useRef, useState } from 'react';
import { Loader2, Lock } from 'lucide-react';
import { authApi } from '../../api/auth';
import { getErrorMessage } from '../../utils/error';
import { btnPrimaryCls, inputCls } from '../UiPrimitives';

interface LoginGateProps {
  onLoginSuccess: () => Promise<void>;
}

export const LoginGate = memo(function LoginGate({ onLoginSuccess }: LoginGateProps) {
  const [loginUser, setLoginUser] = useState('admin');
  const [loginPass, setLoginPass] = useState('');
  const [loginErr, setLoginErr] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const submittingRef = useRef(false);
  const loginUserId = useId();
  const loginPassId = useId();
  const loginErrId = useId();

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    if (submittingRef.current) return;
    submittingRef.current = true;
    setSubmitting(true);
    setLoginErr('');
    try {
      await authApi.login(loginUser, loginPass);
      setLoginPass('');
      await onLoginSuccess();
    } catch (err: unknown) {
      setLoginErr(getErrorMessage(err, '登录失败'));
    } finally {
      submittingRef.current = false;
      setSubmitting(false);
    }
  };

  return (
    <main className="h-dvh flex items-center justify-center surface-canvas p-4">
      <form
        onSubmit={handleLogin}
        aria-busy={submitting}
        className="w-full max-w-sm rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter"
      >
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-blue-600 text-white shadow-sm shadow-blue-600/20">
            <Lock className="h-4 w-4" />
          </div>
          <div>
            <h1 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
              StrmFlow 登录
            </h1>
            <div className="text-[11px] text-ink-muted">请输入管理员凭据以继续</div>
          </div>
        </div>
        {loginErr && (
          <div
            id={loginErrId}
            role="alert"
            className="rounded-lg border border-border-danger bg-surface-danger px-3 py-2 text-xs text-ink-danger"
          >
            {loginErr}
          </div>
        )}
        <div className="space-y-3">
          <div>
            <label
              htmlFor={loginUserId}
              className="block text-xs font-medium text-slate-700 dark:text-zinc-300 mb-1"
            >
              用户名
            </label>
            <input
              id={loginUserId}
              value={loginUser}
              onChange={(e) => setLoginUser(e.target.value)}
              placeholder="用户名"
              autoComplete="username"
              disabled={submitting}
              aria-invalid={Boolean(loginErr)}
              aria-describedby={loginErr ? loginErrId : undefined}
              className={inputCls}
            />
          </div>
          <div>
            <label
              htmlFor={loginPassId}
              className="block text-xs font-medium text-slate-700 dark:text-zinc-300 mb-1"
            >
              密码
            </label>
            <input
              id={loginPassId}
              type="password"
              value={loginPass}
              onChange={(e) => setLoginPass(e.target.value)}
              placeholder="密码"
              autoComplete="current-password"
              disabled={submitting}
              aria-invalid={Boolean(loginErr)}
              aria-describedby={loginErr ? loginErrId : undefined}
              className={inputCls}
            />
          </div>
        </div>
        <button
          type="submit"
          disabled={submitting}
          aria-busy={submitting}
          className={`${btnPrimaryCls} w-full`}
        >
          {submitting ? (
            <>
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              <span>登录中...</span>
            </>
          ) : (
            '登录'
          )}
        </button>
      </form>
    </main>
  );
});
