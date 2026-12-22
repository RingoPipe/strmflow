import { Copy, Loader2 } from 'lucide-react';
import type { AccountPool } from '../../../types';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { btnSecondaryCls, selectCls } from '../../ui/styles';
import { CopySaEmailsBox } from '../CopySaEmailsBox';

interface ExistingPoolSourceSectionProps {
  pools: AccountPool[];
  existingPoolId: string;
  existingPoolError?: string;
  onExistingPoolChange: (poolId: string) => void;
  poolEmailsPreview: string[] | null;
  loadingPoolEmails: boolean;
  onLoadExistingPoolEmails: (poolId: string) => void;
  groupEmail: string;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function ExistingPoolSourceSection({
  pools,
  existingPoolId,
  existingPoolError,
  onExistingPoolChange,
  poolEmailsPreview,
  loadingPoolEmails,
  onLoadExistingPoolEmails,
  groupEmail,
  notify,
}: ExistingPoolSourceSectionProps) {
  return (
    <div className="space-y-3">
      <FormRow label="选择已有 SA 号池" required error={existingPoolError}>
        <div className="flex flex-wrap gap-2">
          <FieldSelect
            value={existingPoolId}
            onChange={(e) => onExistingPoolChange(e.target.value)}
            className={`${selectCls} flex-1`}
          >
            <option value="">-- 请选择号池 --</option>
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name} ({p.account_ids.length} 个成员)
              </option>
            ))}
          </FieldSelect>
          <button
            type="button"
            disabled={!existingPoolId || loadingPoolEmails}
            onClick={() => onLoadExistingPoolEmails(existingPoolId)}
            className={btnSecondaryCls}
          >
            {loadingPoolEmails ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Copy className="h-3.5 w-3.5" />
            )}
            展开 10 个一批邮箱复制
          </button>
        </div>
      </FormRow>
      {poolEmailsPreview && (
        <div className="rounded-lg border border-border-default p-3 bg-white dark:bg-surface-canvas/60">
          <CopySaEmailsBox
            emails={poolEmailsPreview}
            groupEmail={groupEmail.trim() || undefined}
            notify={notify}
          />
        </div>
      )}
    </div>
  );
}
