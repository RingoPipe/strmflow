import type React from 'react';
import { memo, useEffect, useId, useRef, useState } from 'react';
import { Loader2 } from 'lucide-react';
import { authApi } from '../../api/auth';
import { getErrorMessage } from '../../utils/error';
import { btnPrimaryCls, inputCls } from '../ui/styles';
import { BrandLogo } from './BrandLogo';

interface LoginGateProps {
  onLoginSuccess: () => Promise<void>;
}

export const LoginGate = memo(function LoginGate({ onLoginSuccess }: LoginGateProps) {
  const [loginUser, setLoginUser] = useState('admin');
  const [loginPass, setLoginPass] = useState('');
  const [loginErr, setLoginErr] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const submittingRef = useRef(false);
  const mountedRef = useRef(true);
  const userInputRef = useRef<HTMLInputElement>(null);
  const passInputRef = useRef<HTMLInputElement>(null);
  const loginUserId = useId();
  const loginPassId = useId();
  const loginErrId = useId();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!loginErr || submitting) return;
    if (!loginUser.trim()) {
      userInputRef.current?.focus();
    } else {
      passInputRef.current?.focus();
    }
  }, [loginErr, submitting, loginUser]);

  const handleLogin = async (e: React.FormEvent) => {
    e.preventDefault();
    if (submittingRef.current) return;
    submittingRef.current = true;
    setSubmitting(true);
    setLoginErr('');
    try {
      await authApi.login(loginUser, loginPass);
      if (mountedRef.current) {
        setLoginPass('');
      }
      await onLoginSuccess();
    } catch (err: unknown) {
      if (mountedRef.current) {
        setLoginErr(getErrorMessage(err, '登录失败'));
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) {
        setSubmitting(false);
      }
    }
  };

  return (
    <main className="sf-app-shell sf-safe-top sf-safe-bottom overflow-y-auto overscroll-y-contain flex items-center justify-center surface-canvas p-4">
      <form
        onSubmit={handleLogin}
        aria-busy={submitting}
        className="w-full max-w-sm rounded-xl border border-border-default surface-elevated p-6 shadow-modal space-y-4 animate-view-enter"
      >
        <div className="flex items-center gap-3">
          <BrandLogo className="h-9 w-9" />
          <div>
            <h1 className="text-sm font-semibold tracking-tight text-ink-primary">StrmFlow 登录</h1>
            <div className="text-[11px] text-ink-muted">请输入管理员凭据以继续</div>
          </div>
        </div>
        {loginErr && (
          <div
            id={loginErrId}
            role="alert"
            aria-live="assertive"
            className="rounded-lg border border-border-danger bg-surface-danger px-3 py-2 text-xs text-ink-danger"
          >
            {loginErr}
          </div>
        )}
        <div className="space-y-3">
          <div>
            <label
              htmlFor={loginUserId}
              className="block text-xs font-medium text-ink-secondary mb-1"
            >
              用户名
            </label>
            <input
              ref={userInputRef}
              id={loginUserId}
              value={loginUser}
              onChange={(e) => setLoginUser(e.target.value)}
              placeholder="用户名"
              autoComplete="username"
              disabled={submitting}
              aria-required="true"
              aria-invalid={Boolean(loginErr)}
              aria-describedby={loginErr ? loginErrId : undefined}
              className={inputCls}
            />
          </div>
          <div>
            <label
              htmlFor={loginPassId}
              className="block text-xs font-medium text-ink-secondary mb-1"
            >
              密码
            </label>
            <input
              ref={passInputRef}
              id={loginPassId}
              type="password"
              value={loginPass}
              onChange={(e) => setLoginPass(e.target.value)}
              placeholder="密码"
              autoComplete="current-password"
              disabled={submitting}
              aria-required="true"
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
