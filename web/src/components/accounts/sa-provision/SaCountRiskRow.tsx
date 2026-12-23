import { Check } from 'lucide-react';
import { AlertBanner } from '../../ui/AlertBanner';
import { FieldInput, FormRow } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { inputCls } from '../../ui/styles';
import {
  SA_COUNT_PRESETS,
  clampSaCount,
  estimateProvisionSeconds,
  getProjectSaRiskLevel,
} from './saProvisionHelpers';
import type { SaAutoProvisionController } from './useSaAutoProvision';

interface SaCountRiskRowProps {
  ctrl: SaAutoProvisionController;
}

export function SaCountRiskRow({ ctrl }: SaCountRiskRowProps) {
  const riskLevel = getProjectSaRiskLevel(ctrl.projectedProjectSas);

  return (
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
  );
}
