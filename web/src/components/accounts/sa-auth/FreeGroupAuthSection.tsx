import { ExternalLink, Loader2, RefreshCw } from 'lucide-react';
import { FieldInput, FormRow } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnSecondaryCls, inputCls } from '../../ui/styles';
import { formatFreeGroupDriveLabel, type ParsedFreeGroupEmail } from './saAuthHelpers';
import type { FreeGroupCandidate, SaAuthModeVariant } from './types';

interface FreeGroupAuthSectionProps {
  variant: SaAuthModeVariant;
  groupEmail: string;
  onGroupEmailChange: (email: string) => void;
  freeGroupInfo: ParsedFreeGroupEmail;
  freeGroups: FreeGroupCandidate[];
  loadingFreeGroups: boolean;
  scanAdminId: string;
  onScanFreeGroups: (adminAccId?: string, showToast?: boolean) => Promise<void>;
}

export function FreeGroupAuthSection({
  variant,
  groupEmail,
  onGroupEmailChange,
  freeGroupInfo,
  freeGroups,
  loadingFreeGroups,
  scanAdminId,
  onScanFreeGroups,
}: FreeGroupAuthSectionProps) {
  if (variant === 'pool_modal') {
    return (
      <FormRow label="免费群组邮箱 (选填)" tip="可留空生成清单，或填免费群邮箱">
        <FieldInput
          value={groupEmail}
          onChange={(e) => onGroupEmailChange(e.target.value)}
          placeholder="your-group@googlegroups.com"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
    );
  }

  return (
    <div className="rounded-lg border border-border-subtle p-3.5 space-y-2 bg-surface-subtle/40">
      <FormRow label="已有 / 新建免费群邮箱 (选填)" tip="填免费群邮箱，或点右侧反查">
        <div className="space-y-2">
          <div className="flex flex-wrap gap-2">
            <FieldInput
              value={groupEmail}
              onChange={(e) => onGroupEmailChange(e.target.value)}
              placeholder="填已有或新建的 xxx@googlegroups.com（留空也能生成复制清单）"
              className={`${inputCls} font-mono text-xs flex-1 min-w-[240px]`}
            />
            <button
              type="button"
              disabled={loadingFreeGroups || !scanAdminId}
              title={
                scanAdminId ? '反查共享盘成员中的免费群组' : '请先选择共享盘管理员或 Google 账号'
              }
              onClick={() => void onScanFreeGroups(scanAdminId, true)}
              className={btnSecondaryCls}
            >
              {loadingFreeGroups ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <RefreshCw className="h-3.5 w-3.5" />
              )}
              从共享盘反查已有群
            </button>
            <a
              href={freeGroupInfo.manageUrl}
              target="_blank"
              rel="noopener noreferrer"
              className={btnSecondaryCls}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              {freeGroupInfo.isFreeGroupEmail ? '打开该群成员页' : '查看我的免费群'}
            </a>
          </div>

          {freeGroups.length > 0 && (
            <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
              <span className="text-[11px] text-ink-muted">点击选用已有免费群：</span>
              <ToggleButtonGroup
                ariaLabel="选用已有免费群"
                className="inline-flex flex-wrap items-center gap-1.5"
              >
                {freeGroups.map((fg) => {
                  const active = freeGroupInfo.trimmed.toLowerCase() === fg.email.toLowerCase();
                  const drvLabel = formatFreeGroupDriveLabel(fg.drive_names);
                  return (
                    <ToggleButton
                      key={fg.email}
                      pressed={active}
                      onClick={() => onGroupEmailChange(fg.email)}
                      className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] transition-colors ${
                        active
                          ? 'border-ink-primary bg-surface-subtle text-ink-primary font-medium'
                          : 'border-border-default bg-surface-card text-ink-secondary hover:border-border-strong'
                      }`}
                    >
                      <span className="font-mono">{fg.email}</span>
                      <span className="text-[10px] text-ink-muted">· {drvLabel}</span>
                    </ToggleButton>
                  );
                })}
              </ToggleButtonGroup>
            </div>
          )}
        </div>
      </FormRow>
    </div>
  );
}
