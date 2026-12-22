import { AlertTriangle, Check, Loader2, RefreshCw } from 'lucide-react';
import type { AccountPool } from '../../../types/accounts';
import { AlertBanner } from '../../ui/AlertBanner';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { GcpApiEnableCard } from '../GcpApiEnableCard';
import { getAccountScopeTags } from '../accountFilters';
import {
  SA_COUNT_PRESETS,
  clampSaCount,
  estimateProvisionSeconds,
  getProjectSaRiskLevel,
} from './saProvisionHelpers';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface GcpProjectQuotaSectionProps {
  ctrl: SaAutoProvisionController;
  pools: AccountPool[];
  onOpenAddOAuth: (scopeMode: string) => void;
}

export function GcpProjectQuotaSection({
  ctrl,
  pools,
  onOpenAddOAuth,
}: GcpProjectQuotaSectionProps) {
  const riskLevel = getProjectSaRiskLevel(ctrl.projectedProjectSas);

  return (
    <div className="space-y-1">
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
              onClick={() => void ctrl.handleLoadProjects()}
              className={btnSecondaryCls}
            >
              {ctrl.loadingProjects ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <RefreshCw className="h-3.5 w-3.5" />
              )}
              读取 GCP 项目
            </button>
          </div>
          {(!ctrl.gcpAccountId || !ctrl.selectedGcpHasScope) && (
            <div className="rounded-lg border border-border-default bg-surface-subtle/70 px-3 py-2 text-xs text-slate-700 dark:text-zinc-300 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-start gap-2">
                <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5 text-amber-500" />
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

      <FormRow label="目标 GCP 项目" required error={ctrl.fieldErrors.projectId} group>
        <div className="space-y-2">
          <div className="flex items-center gap-4">
            <Switch
              checked={ctrl.createNewProject}
              onChange={ctrl.setCreateNewProject}
              label="自动新建一个独立的 GCP 项目（单项目已有 ≥30 SA 时推荐开启）"
            />
          </div>
          {ctrl.createNewProject ? (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
              <input
                aria-label="新项目显示名"
                value={ctrl.newProjectName}
                onChange={(e) => ctrl.setNewProjectName(e.target.value)}
                placeholder="新项目显示名，如 StrmFlow Pool 2"
                className={inputCls}
              />
              <input
                aria-label="自定义 Project ID"
                value={ctrl.projectId}
                onChange={(e) => ctrl.setProjectId(e.target.value)}
                placeholder="自定义 Project ID（留空自动生成全局唯一 ID）"
                className={`${inputCls} font-mono text-xs`}
              />
            </div>
          ) : (
            <div className="flex flex-wrap gap-2">
              {ctrl.projects.length > 0 ? (
                <select
                  aria-label="选择 GCP 项目"
                  aria-invalid={ctrl.fieldErrors.projectId ? true : undefined}
                  value={ctrl.projectId}
                  onChange={(e) => ctrl.handleProjectSelect(e.target.value)}
                  className={`${selectCls} flex-1 font-mono text-xs`}
                >
                  <option value="">-- 请选择 GCP 项目 --</option>
                  {ctrl.projects.map((p) => (
                    <option key={p.project_id} value={p.project_id}>
                      {p.project_id} · {p.name}
                      {p.existing_sa_count != null ? ` (已有 ${p.existing_sa_count} SA)` : ''}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  aria-label="GCP Project ID"
                  aria-invalid={ctrl.fieldErrors.projectId ? true : undefined}
                  value={ctrl.projectId}
                  onChange={(e) => ctrl.setProjectId(e.target.value)}
                  placeholder="点击上方「读取 GCP 项目」自动拉取，或直接手填 Project ID"
                  className={`${inputCls} flex-1 font-mono text-xs`}
                />
              )}
              {ctrl.selectedProject && ctrl.selectedProject.drive_api_enabled != null && (
                <span
                  className={`inline-flex items-center rounded-md border px-2.5 text-xs ${
                    ctrl.selectedProject.drive_api_enabled
                      ? 'border-border-success bg-surface-success text-ink-success'
                      : 'border-border-warning bg-surface-warning text-ink-warning'
                  }`}
                >
                  Drive API {ctrl.selectedProject.drive_api_enabled ? '已启用' : '将自动启用'}
                </span>
              )}
            </div>
          )}
        </div>
      </FormRow>

      <FormRow
        label="签发数量与风控水位"
        required
        error={ctrl.fieldErrors.saCount}
        tip="单项目上限 100，推荐 20～30 个"
      >
        <div className="space-y-2">
          <div className="flex flex-wrap items-center gap-2">
            <ToggleButtonGroup
              ariaLabel="签发数量预设"
              className="inline-flex flex-wrap items-center gap-2"
            >
              {SA_COUNT_PRESETS.map((n) => (
                <ToggleButton
                  key={n}
                  pressed={ctrl.saCount === n}
                  onClick={() => ctrl.setSaCount(n)}
                  className={`rounded-md border px-2.5 py-1 text-xs font-medium transition-colors ${
                    ctrl.saCount === n
                      ? 'border-ink-primary bg-surface-subtle text-ink-primary font-semibold'
                      : 'border-border-default bg-surface-card text-slate-600 dark:text-zinc-300 hover:border-slate-300'
                  }`}
                >
                  {n} 个
                </ToggleButton>
              ))}
            </ToggleButtonGroup>
            <FieldInput
              type="number"
              min={1}
              max={100}
              value={ctrl.saCount}
              onChange={(e) => ctrl.setSaCount(clampSaCount(e.target.value))}
              className={`${inputCls} w-24 font-mono text-xs`}
            />
            <span className="text-xs text-ink-muted">
              预计温和耗时 ≈ {estimateProvisionSeconds(ctrl.saCount)} 秒
            </span>
          </div>

          {riskLevel === 'high' ? (
            <AlertBanner variant="danger" compact>
              高风控预警：签发后将达 <b>{ctrl.projectedProjectSas} 个</b> SA（超 50
              个建议线），易触发审查或冻结，建议新建 GCP 项目分摊。
            </AlertBanner>
          ) : riskLevel === 'medium' ? (
            <AlertBanner variant="warning" live="polite" compact>
              中等水位提示：签发后将达 <b>{ctrl.projectedProjectSas} 个</b> SA（推荐 20～30
              个，继续扩容建议分项目）。
            </AlertBanner>
          ) : (
            <div className="inline-flex items-center gap-1.5 text-xs text-emerald-700 dark:text-emerald-400">
              <Check className="h-3.5 w-3.5 shrink-0" />
              <span>
                安全水位：签发后预计 {ctrl.projectedProjectSas} 个 SA（位于 20～30 推荐区间内）。
              </span>
            </div>
          )}
        </div>
      </FormRow>

      <FormRow label="前缀与归属号池" group>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-2">
          <input
            aria-label="SA ID 前缀"
            value={ctrl.saPrefix}
            onChange={(e) => ctrl.setSaPrefix(e.target.value)}
            placeholder="SA ID 前缀，如 sf-sa"
            className={`${inputCls} font-mono text-xs`}
          />
          <select
            aria-label="归属号池"
            value={ctrl.targetPoolId}
            onChange={(e) => ctrl.setTargetPoolId(e.target.value)}
            className={selectCls}
          >
            <option value="">自动新建号池</option>
            {pools.map((p) => (
              <option key={p.id} value={p.id}>
                并入已有号池：{p.name} ({p.account_ids.length} 成员)
              </option>
            ))}
          </select>
          {!ctrl.targetPoolId && (
            <input
              aria-label="新号池名称"
              value={ctrl.newPoolName}
              onChange={(e) => ctrl.setNewPoolName(e.target.value)}
              placeholder="新号池名称（留空自动命名）"
              className={inputCls}
            />
          )}
        </div>
      </FormRow>

      <FormRow
        label="本地只读安全锁"
        tip="开启后本地拒绝写入与删除"
        extra="需去重或回传元数据时可随时关闭。"
      >
        <div className="pt-1">
          <Switch
            checked={ctrl.readOnlyLock}
            onChange={ctrl.setReadOnlyLock}
            label="新签发的 SA 默认启用本地只读安全锁"
          />
        </div>
      </FormRow>
    </div>
  );
}
