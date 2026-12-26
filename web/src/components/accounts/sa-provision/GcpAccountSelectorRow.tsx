import { AlertTriangle, Loader2, RefreshCw } from 'lucide-react';
import { FieldSelect, FormRow } from '../../ui/FormControls';
import { btnPrimaryCls, btnSecondaryCls, selectCls } from '../../ui/styles';
import { GcpApiEnableCard } from '../GcpApiEnableCard';
import { getAccountScopeTags } from '../accountFilters';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface GcpAccountSelectorRowProps {
  ctrl: SaAutoProvisionController;
  onOpenAddOAuth: (scopeMode: string) => void;
}

export function GcpAccountSelectorRow({ ctrl, onOpenAddOAuth }: GcpAccountSelectorRowProps) {
  return (
    <FormRow
      label="GCP 建号账号 (A)"
      required
      error={ctrl.fieldErrors.gcpAccountId}
      tip="需含 cloud-platform 权限"
    >
      <div className="space-y-2">
        <div className="flex flex-wrap gap-2">
          <FieldSelect
            value={ctrl.gcpAccountId}
            onChange={(e) => ctrl.handleGcpAccountChange(e.target.value)}
            className={`${selectCls} min-w-0 w-full sm:flex-1 sm:min-w-[220px]`}
          >
            <option value="">
              {ctrl.gcpCapableAccounts.length > 0
                ? '-- 请选择带 [GCP建号] 权限的 OAuth 账号 --'
                : '-- 暂无 GCP 建号账号，请先点击下方授权 --'}
            </option>
            {ctrl.oauthAccounts.map((a) => {
              const tags = getAccountScopeTags(a);
              return (
                <option key={a.id} value={a.id}>
                  {a.name} ({a.email})
                  {tags.length > 0 ? ` [${tags.join('/')}]` : ' [仅旧Drive权限]'}
                </option>
              );
            })}
          </FieldSelect>
          <button
            type="button"
            disabled={!ctrl.gcpAccountId || ctrl.loadingProjects}
            aria-busy={ctrl.loadingProjects || undefined}
            onClick={() => void ctrl.handleLoadProjects()}
            className={btnSecondaryCls}
          >
            {ctrl.loadingProjects ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            读取 GCP 项目
          </button>
        </div>
        {(!ctrl.gcpAccountId || !ctrl.selectedGcpHasScope) && (
          <div className="rounded-lg border border-border-default bg-surface-subtle/70 px-3 py-2 text-xs text-ink-secondary flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-start gap-2">
              <AlertTriangle
                className="h-3.5 w-3.5 shrink-0 mt-0.5 text-amber-500"
                aria-hidden="true"
              />
              <span>
                {ctrl.gcpCapableAccounts.length === 0
                  ? '尚未授权带 GCP 建号权限 (cloud-platform) 的 OAuth 账号。'
                  : '当前账号未检测到 [GCP建号] 权限，直接建号可能返回 403 Scope 不足。'}
              </span>
            </div>
            <button
              type="button"
              onClick={() => onOpenAddOAuth('gcp_sa_builder')}
              className={btnPrimaryCls}
            >
              立即授权 GCP 建号账号
            </button>
          </div>
        )}
        {ctrl.gcpApiError && (
          <GcpApiEnableCard
            mode="error"
            errorText={ctrl.gcpApiError}
            clientId={ctrl.selectedGcpAccount?.client_id || ''}
            highlightOrgGroup={ctrl.authMode === 'org_group'}
            retrying={ctrl.loadingProjects}
            onRetry={() => void ctrl.handleLoadProjects()}
            onDismiss={() => ctrl.setGcpApiError('')}
          />
        )}
      </div>
    </FormRow>
  );
}
