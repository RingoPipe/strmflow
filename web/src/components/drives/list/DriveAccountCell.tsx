import { MetaTag } from '../../ui/PrecisionPrimitives';
import { tableTdCls } from '../../ui/styles';
import type { DriveCarrierMeta } from './driveListTypes';

export function DriveAccountCell({ carrierMeta }: { carrierMeta: DriveCarrierMeta }) {
  const { accountName, watchAccountName, carrierBadge } = carrierMeta;

  return (
    <td className={`${tableTdCls} border-b-0 text-xs whitespace-nowrap`}>
      <div className="text-ink-primary font-medium">{accountName}</div>
      <div className="mt-1 flex flex-wrap items-center gap-1">
        {watchAccountName && (
          <MetaTag title="专用 Webhook / 增量通知监听账号">Push：{watchAccountName}</MetaTag>
        )}
        {carrierBadge && <MetaTag title={carrierBadge.title}>{carrierBadge.label}</MetaTag>}
      </div>
    </td>
  );
}
