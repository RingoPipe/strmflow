import { Loader2, RefreshCw } from 'lucide-react';
import type { GoogleAccount, OrgGroupBrief } from '../../../types';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { formatOAuthAccountOptionLabel } from './saAuthHelpers';
import type { SaAuthFieldErrors, SaAuthModeVariant } from './types';

interface OrgGroupAuthSectionProps {
  variant: SaAuthModeVariant;
  oauthAccounts: GoogleAccount[];
  orgGroupAccountId: string;
  onOrgGroupAccountIdChange: (id: string) => void;
  groupEmail: string;
  onGroupEmailChange: (email: string) => void;
  trimmedGroupEmail: string;
  groupName: string;
  onGroupNameChange?: (name: string) => void;
  createGroupIfMissing: boolean;
  onCreateGroupIfMissingChange?: (val: boolean) => void;
  orgGroups: OrgGroupBrief[];
  loadingOrgGroups: boolean;
  onClearOrgGroups: () => void;
  onLoadOrgGroups: (accountId: string) => Promise<void>;
  fieldErrors?: SaAuthFieldErrors;
}

export function OrgGroupAuthSection({
  variant,
  oauthAccounts,
  orgGroupAccountId,
  onOrgGroupAccountIdChange,
  groupEmail,
  onGroupEmailChange,
  trimmedGroupEmail,
  groupName,
  onGroupNameChange,
  createGroupIfMissing,
  onCreateGroupIfMissingChange,
  orgGroups,
  loadingOrgGroups,
  onClearOrgGroups,
  onLoadOrgGroups,
  fieldErrors = {},
}: OrgGroupAuthSectionProps) {
  if (variant === 'pool_modal') {
    return (
      <>
        <FormRow label="域名群组管理员" required error={fieldErrors.orgGroupAccountId}>
          <div className="flex gap-2">
            <FieldSelect
              value={orgGroupAccountId}
              onChange={(e) => {
                onOrgGroupAccountIdChange(e.target.value);
                onClearOrgGroups();
              }}
              className={selectCls}
            >
              <option value="">-- 请选择域名群组管理员 OAuth 账号 --</option>
              {oauthAccounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {formatOAuthAccountOptionLabel(a, false)}
                </option>
              ))}
            </FieldSelect>
            <button
              type="button"
              disabled={loadingOrgGroups || !orgGroupAccountId}
              onClick={() => void onLoadOrgGroups(orgGroupAccountId)}
              className={`${btnSecondaryCls} shrink-0`}
            >
              {loadingOrgGroups ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <RefreshCw className="h-3.5 w-3.5" />
              )}
              读取已有群组
            </button>
          </div>
        </FormRow>
        <FormRow
          label="组织群组邮箱"
          required
          error={fieldErrors.groupEmail}
          tip="填写新建或已有域名群组邮箱（若不存在将自动创建）"
        >
          <div className="space-y-1.5">
            <FieldInput
              value={groupEmail}
              onChange={(e) => onGroupEmailChange(e.target.value)}
              placeholder="sa-pool@your-domain.com"
              className={`${inputCls} font-mono text-xs`}
            />
            {orgGroups.length > 0 && (
              <ToggleButtonGroup ariaLabel="选用已有组织群组" className="flex flex-wrap gap-1.5">
                {orgGroups.map((g) => (
                  <ToggleButton
                    key={g.email}
                    pressed={trimmedGroupEmail.toLowerCase() === g.email.toLowerCase()}
                    onClick={() => onGroupEmailChange(g.email)}
                    className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                      trimmedGroupEmail.toLowerCase() === g.email.toLowerCase()
                        ? 'border-ink-primary bg-surface-subtle text-ink-primary font-medium'
                        : 'border-border-default bg-surface-card text-ink-secondary hover:border-border-strong'
                    }`}
                  >
                    {g.email}
                    {g.direct_members_count != null ? ` (${g.direct_members_count}人)` : ''}
                  </ToggleButton>
                ))}
              </ToggleButtonGroup>
            )}
          </div>
        </FormRow>
      </>
    );
  }

  return (
    <div className="rounded-lg border border-border-subtle p-3.5 space-y-1 bg-surface-subtle/40">
      <FormRow
        label="域名群组管理员 (C)"
        required
        error={fieldErrors.orgGroupAccountId}
        tip="需含 Workspace 群组管理权限"
      >
        <FieldSelect
          value={orgGroupAccountId}
          onChange={(e) => onOrgGroupAccountIdChange(e.target.value)}
          className={selectCls}
        >
          <option value="">-- 请选择域名群组管理员 OAuth 账号 --</option>
          {oauthAccounts.map((a) => (
            <option key={a.id} value={a.id}>
              {formatOAuthAccountOptionLabel(a, true)}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow
        label="目标组织群组邮箱"
        required
        error={fieldErrors.groupEmail}
        tip="需在后台允许外部成员加入"
        extra="示例：sa-pool@your-domain.com，需在后台允许外部成员。"
        group
      >
        <div className="grid grid-cols-1 md:grid-cols-2 gap-2">
          <input
            aria-label="目标组织群组邮箱"
            aria-invalid={fieldErrors.groupEmail ? true : undefined}
            value={groupEmail}
            onChange={(e) => onGroupEmailChange(e.target.value)}
            placeholder="sa-pool@your-domain.com"
            className={`${inputCls} font-mono text-xs`}
          />
          <input
            aria-label="群组显示名"
            value={groupName}
            onChange={(e) => onGroupNameChange?.(e.target.value)}
            placeholder="群组显示名（新建时使用）"
            className={inputCls}
          />
        </div>
      </FormRow>
      <FormRow label="群组不存在时">
        <div className="pt-1">
          <Switch
            checked={createGroupIfMissing}
            onChange={(v) => onCreateGroupIfMissingChange?.(v)}
            label="自动调用 Admin Directory API 创建该群组并尝试开启外部成员"
          />
        </div>
      </FormRow>
    </div>
  );
}
