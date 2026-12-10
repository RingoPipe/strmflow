import { ArrowRight, Loader2, Trash2 } from 'lucide-react';
import type { AccountPool } from '../../../types';
import { FieldGroup, Modal, btnDangerCls, btnSecondaryCls } from '../../UiPrimitives';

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
      onClose={() => !busy && onClose()}
      footer={
        <div className="flex items-center justify-end gap-2">
          <button type="button" disabled={busy} onClick={onClose} className={btnSecondaryCls}>
            取消
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void onConfirm()}
            className={btnDangerCls}
          >
            {busy ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Trash2 className="h-3.5 w-3.5" />
            )}
            确认删除号池
          </button>
        </div>
      }
    >
      <div className="space-y-3 text-xs">
        <FieldGroup
          legend="删除号池后，已绑定此号池的共享盘会自动回落到网盘主账号，不会影响任何云端文件。请选择对池内本地账号的处理方式："
          legendClassName="block w-full p-0 mb-3 text-slate-600 dark:text-zinc-300"
        >
          <div className="space-y-2">
            <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 p-2.5 cursor-pointer">
              <input
                type="radio"
                name="deletePoolScope"
                checked={!includeLocalSas}
                onChange={() => onIncludeLocalSasChange(false)}
                className="mt-0.5"
              />
              <div>
                <div className="font-medium text-slate-800 dark:text-zinc-100">
                  仅删除号池分组（保留池内账号记录）
                </div>
                <div className="text-[11px] text-ink-muted">
                  账号仍保留在「Google 账号」列表里，后续可编入其他号池。
                </div>
              </div>
            </label>
            <label className="flex items-start gap-2.5 rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-2.5 cursor-pointer">
              <input
                type="radio"
                name="deletePoolScope"
                checked={includeLocalSas}
                onChange={() => onIncludeLocalSasChange(true)}
                className="mt-0.5"
              />
              <div>
                <div className="font-medium text-slate-800 dark:text-zinc-100">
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
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-2.5 flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-slate-600 dark:text-zinc-400">
            需要连同共享盘权限、域名群组或 GCP 云端 SA 一起彻底清理？
          </span>
          <button
            type="button"
            onClick={() => {
              onClose();
              onOpenFullCleanup(pool);
            }}
            className="inline-flex items-center gap-1 rounded border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1 text-[11px] font-medium text-slate-700 dark:text-zinc-200 hover:bg-slate-50 dark:hover:bg-zinc-800"
          >
            <span>打开全链路清理</span>
            <ArrowRight className="h-3.5 w-3.5 shrink-0" />
          </button>
        </div>
      </div>
    </Modal>
  );
}
