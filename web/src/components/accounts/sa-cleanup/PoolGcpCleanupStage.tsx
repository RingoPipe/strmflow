import type { GoogleAccount } from '../../../types/accounts';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { selectCls } from '../../ui/styles';

interface PoolGcpCleanupStageProps {
  oauthAccounts: GoogleAccount[];
  gcpAccountId: string;
  gcpAccountError?: string;
  onGcpAccountChange: (nextId: string) => void;
  onResetReport: () => void;
}

export function PoolGcpCleanupStage({
  oauthAccounts,
  gcpAccountId,
  gcpAccountError,
  onGcpAccountChange,
  onResetReport,
}: PoolGcpCleanupStageProps) {
  return (
    <div className="space-y-2">
      <div className="text-[11px] text-ink-muted">
        云端 SA 删除后本地私钥立即失效，建议同时勾选本地记录清理。
      </div>
      <FormRow label="GCP 建号账号" required error={gcpAccountError}>
        <FieldSelect
          value={gcpAccountId}
          onChange={(e) => {
            onGcpAccountChange(e.target.value);
            onResetReport();
          }}
          className={selectCls}
        >
          <option value="">-- 请选择带 cloud-platform 权限的账号 --</option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.name} ({a.email})
            </option>
          ))}
        </FieldSelect>
      </FormRow>
    </div>
  );
}
