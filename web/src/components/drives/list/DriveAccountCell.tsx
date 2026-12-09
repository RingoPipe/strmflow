import { tableTdCls } from '../../UiPrimitives';
import type { DriveCarrierMeta } from './driveListTypes';

export function DriveAccountCell({ carrierMeta }: { carrierMeta: DriveCarrierMeta }) {
  const { accountName, watchAccountName, carrierBadge } = carrierMeta;

  return (
    <td className={`${tableTdCls} text-xs whitespace-nowrap`}>
      <div>{accountName}</div>
      <div className="mt-0.5 flex flex-wrap items-center gap-1">
        {watchAccountName && (
          <span
            title="专用 Webhook / 增量通知监听账号"
            className="inline-flex items-center gap-1 rounded bg-emerald-50 dark:bg-emerald-950/60 border border-emerald-200/70 dark:border-emerald-800/70 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 dark:text-emerald-300"
          >
            Push号：{watchAccountName}
          </span>
        )}
        {carrierBadge?.kind === 'pool' ? (
          <span
            title={carrierBadge.title}
            className="inline-flex items-center gap-1 rounded bg-indigo-50 dark:bg-indigo-950/60 border border-indigo-200/70 dark:border-indigo-800/70 px-1.5 py-0.5 text-[10px] font-medium text-indigo-700 dark:text-indigo-300"
          >
            {carrierBadge.label}
          </span>
        ) : carrierBadge?.kind === 'single' ? (
          <span
            title={carrierBadge.title}
            className="inline-flex items-center gap-1 rounded bg-slate-100 dark:bg-zinc-800 border border-slate-200/70 dark:border-zinc-700 px-1.5 py-0.5 text-[10px] font-medium text-slate-600 dark:text-zinc-300"
          >
            {carrierBadge.label}
          </span>
        ) : null}
      </div>
    </td>
  );
}
