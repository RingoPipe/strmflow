import { AlertTriangle, RefreshCw } from 'lucide-react';
import { Modal } from '../Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../styles';

interface ModalLoadErrorShellProps {
  open: boolean;
  label: string;
  contextDescription: string;
  errorMessage: string;
  onClose: () => void;
  onRetry: () => void;
}

export function ModalLoadErrorShell({
  open,
  label,
  contextDescription,
  errorMessage,
  onClose,
  onRetry,
}: ModalLoadErrorShellProps) {
  return (
    <Modal
      open={open}
      title={`${label} 加载失败`}
      widthCls="max-w-[480px]"
      onClose={onClose}
      footer={
        <>
          <button type="button" onClick={onClose} className={btnSecondaryCls}>
            关闭
          </button>
          <button type="button" onClick={onRetry} className={btnPrimaryCls}>
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            <span>重试加载</span>
          </button>
        </>
      }
    >
      <div role="alert" className="space-y-4">
        <div className="flex items-start gap-3.5">
          <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-border-danger/60 bg-surface-danger text-ink-danger">
            <AlertTriangle className="h-5 w-5" aria-hidden="true" />
          </div>
          <p className="pt-0.5 text-[13.5px] leading-relaxed text-slate-800 dark:text-zinc-200">
            该窗口模块加载失败，{contextDescription}。
          </p>
        </div>
        <div className="rounded-lg border border-border-danger/70 bg-surface-danger/70 px-3.5 py-2.5 font-mono text-xs leading-relaxed text-ink-danger break-words">
          {errorMessage}
        </div>
      </div>
    </Modal>
  );
}
