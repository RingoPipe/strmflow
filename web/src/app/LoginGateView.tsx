import { LazyChunkBoundary } from '../components/ui/LazyChunkBoundary';
import { Skeleton } from '../components/ui/Status';
import { loginGateLoader } from './appLoaders';

function LoginGateFallback() {
  return (
    <main className="sf-app-shell sf-safe-top sf-safe-bottom overflow-y-auto overscroll-y-contain flex items-center justify-center surface-canvas p-4">
      <div
        role="status"
        aria-live="polite"
        aria-busy="true"
        aria-label="正在加载登录页面"
        className="w-full max-w-sm rounded-xl border border-border-default surface-elevated p-6 shadow-modal space-y-4"
      >
        <div className="flex items-center gap-3">
          <Skeleton className="h-9 w-9 rounded-lg" />
          <div className="space-y-1.5 flex-1">
            <Skeleton className="h-4 w-28" />
            <Skeleton className="h-3 w-40" />
          </div>
        </div>
        <Skeleton className="h-9 w-full rounded-lg" />
        <Skeleton className="h-9 w-full rounded-lg" />
        <Skeleton className="h-9 w-full rounded-lg" />
      </div>
    </main>
  );
}

interface LoginGateViewProps {
  onLoginSuccess: () => Promise<void>;
}

export function LoginGateView({ onLoginSuccess }: LoginGateViewProps) {
  return (
    <LazyChunkBoundary
      loader={loginGateLoader}
      label="登录页面"
      description="登录模块加载失败，请重试加载。"
      fallback={<LoginGateFallback />}
      render={(LoginGate) => <LoginGate onLoginSuccess={onLoginSuccess} />}
    />
  );
}
