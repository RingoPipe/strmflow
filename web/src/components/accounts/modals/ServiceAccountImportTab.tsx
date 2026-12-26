import { FolderUp, Loader2, ShieldCheck } from 'lucide-react';
import type { AccountPool } from '../../../types/accounts';
import { Panel } from '../../ui/Layout';
import { btnPrimaryCls } from '../../ui/styles';
import { SaImportOptionsSection } from './sa-import/SaImportOptionsSection';
import { SaJsonSourceSection } from './sa-import/SaJsonSourceSection';
import { SaPoolTargetSection } from './sa-import/SaPoolTargetSection';
import { useServiceAccountImport } from './sa-import/useServiceAccountImport';

export function ServiceAccountImportTab({
  pools,
  onImported,
}: {
  pools: AccountPool[];
  onImported: () => Promise<void>;
}) {
  const form = useServiceAccountImport({ pools, onImported });

  return (
    <Panel
      title="批量导入 Google Service Account (SA) JSON"
      right={
        <span className="inline-flex items-center gap-1 text-xs text-ink-success">
          <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> 私钥落库后自动脱敏，接口不回显
        </span>
      }
    >
      <div className="space-y-2">
        <SaJsonSourceSection
          saText={form.saText}
          saTextError={form.saTextError}
          loadedFileCount={form.loadedFileCount}
          onSaTextChange={form.handleSaTextChange}
          onFilesSelected={form.handleFilesSelected}
        />

        <SaImportOptionsSection
          namePrefix={form.namePrefix}
          qpsLimit={form.qpsLimit}
          readOnlyLock={form.readOnlyLock}
          onNamePrefixChange={form.setNamePrefix}
          onQpsLimitChange={form.setQpsLimit}
          onReadOnlyLockChange={form.setReadOnlyLock}
        />

        <SaPoolTargetSection
          pools={pools}
          poolMode={form.poolMode}
          targetPoolId={form.targetPoolId}
          newPoolName={form.newPoolName}
          onPoolModeChange={form.handlePoolModeChange}
          onTargetPoolIdChange={form.setTargetPoolId}
          onNewPoolNameChange={form.setNewPoolName}
        />

        <div className="flex justify-end pt-3">
          <button
            type="button"
            disabled={form.busy}
            aria-busy={form.busy || undefined}
            onClick={() => void form.handleImport()}
            className={btnPrimaryCls}
          >
            {form.busy ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <FolderUp className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            校验私钥并批量导入
          </button>
        </div>
      </div>
    </Panel>
  );
}
