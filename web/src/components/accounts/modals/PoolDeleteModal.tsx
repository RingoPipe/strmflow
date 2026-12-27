import { ArrowRight, Loader2, Trash2 } from 'lucide-react';
import type { AccountPool } from '../../../types/accounts';
import { FieldGroup } from '../../ui/FormControls';
import { Modal } from '../../ui/Modal';
import { btnDangerToolbarCls, btnSecondaryCls } from '../../ui/styles';

export function PoolDeleteModal({
  open = true,
  pool,
  includeLocalSas,
  busy,
  onIncludeLocalSasChange,
  onConfirm,
  onOpenFullCleanup,
  onClose,
}: {
  open?: boolean;
  pool: AccountPool;
  includeLocalSas: boolean;
  busy: boolean;
  onIncludeLocalSasChange: (val: boolean) => void;
  onConfirm: () => Promise<void>;
  onOpenFullCleanup: (pool: AccountPool) => void;
  onClose: () => void;
}) {
  return (
    <Modal
      open={open}
      title={`删除号池 · ${pool.name}`}
      widthCls="max-w-lg"
      busy={busy}
      onClose={() => !busy && onClose()}
      footer={
        <div className="flex items-center justify-end gap-2">
          <button type="button" disabled={busy} onClick={onClose} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={busy}
            aria-busy={busy || undefined}
            onClick={() => void onConfirm()}
            className={btnDangerToolbarCls}
          >
            {busy ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            确认删除号池
          </button>
        </div>
      }
    >
      <div className="space-y-3 text-xs">
        <FieldGroup
          legend="删除后，绑定共享盘将回落到主账号，不影响云端文件。选择本地账号处理方式："
          legendClassName="block w-full p-0 mb-3 text-ink-secondary"
        >
          <div className="space-y-2">
            <label className="flex items-start gap-2.5 rounded-lg border border-border-default p-2.5 cursor-pointer">
              <input
                type="radio"
                name="deletePoolScope"
                checked={!includeLocalSas}
                onChange={() => onIncludeLocalSasChange(false)}
                className="mt-0.5"
              />
              <div>
                <div className="font-medium text-ink-primary">
                  仅删除号池分组（保留池内账号记录）
                </div>
                <div className="text-[11px] text-ink-muted">
                  账号仍保留在「Google 账号」列表里，后续可编入其他号池。
                </div>
              </div>
            </label>
            <label className="flex items-start gap-2.5 rounded-lg border border-border-default bg-surface-card p-2.5 cursor-pointer">
              <input
                type="radio"
                name="deletePoolScope"
                checked={includeLocalSas}
                onChange={() => onIncludeLocalSasChange(true)}
                className="mt-0.5"
              />
              <div>
                <div className="font-medium text-ink-primary">
                  删除号池 + 同步删除池内本地 SA 记录（仅删本地，不动云端）
                </div>
                <div className="text-[11px] text-ink-muted">
                  仅删除本池独享的 Service Account 本地记录（绝不删个人 OAuth
                  账号或被其他号池/网盘引用的账号）。
                </div>
              </div>
            </label>
          </div>
        </FieldGroup>
        <div className="rounded-lg border border-border-default bg-surface-subtle/70 p-2.5 flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            需要连同共享盘权限、域名群组或 GCP 云端 SA 一起彻底清理？
          </span>
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              onClose();
              onOpenFullCleanup(pool);
            }}
            className="inline-flex items-center gap-1 h-7 max-lg:min-h-[44px] rounded-md border border-control-border bg-surface-card px-2.5 text-[11px] leading-none font-medium text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle disabled:opacity-50"
          >
            <span>打开云端与本地清理</span>
            <ArrowRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          </button>
        </div>
      </div>
    </Modal>
  );
}
