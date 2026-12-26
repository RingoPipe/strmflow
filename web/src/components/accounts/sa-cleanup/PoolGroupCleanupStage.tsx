import { ExternalLink, Loader2, RefreshCw } from 'lucide-react';
import type { GoogleAccount, OrgGroupBrief } from '../../../types/accounts';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../ui/ToggleButtonGroup';
import { btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';

interface PoolGroupCleanupStageProps {
  oauthAccounts: GoogleAccount[];
  orgGroupAdminId: string;
  orgGroups: OrgGroupBrief[];
  loadingOrgGroups: boolean;
  groupEmail: string;
  isFreeGroupEmailInput: boolean;
  freeGroupManageUrl: string;
  removeOrgMembers: boolean;
  deleteOrgGroup: boolean;
  orgGroupAdminError?: string;
  groupEmailError?: string;
  onOrgGroupAdminChange: (nextAdminId: string) => void;
  onLoadOrgGroups: (accId: string) => Promise<void>;
  onGroupEmailChange: (nextEmail: string) => void;
  onRemoveOrgMembersChange: (checked: boolean) => void;
  onDeleteOrgGroupChange: (checked: boolean) => void;
  onResetReport: () => void;
}

export function PoolGroupCleanupStage({
  oauthAccounts,
  orgGroupAdminId,
  orgGroups,
  loadingOrgGroups,
  groupEmail,
  isFreeGroupEmailInput,
  freeGroupManageUrl,
  removeOrgMembers,
  deleteOrgGroup,
  orgGroupAdminError,
  groupEmailError,
  onOrgGroupAdminChange,
  onLoadOrgGroups,
  onGroupEmailChange,
  onRemoveOrgMembersChange,
  onDeleteOrgGroupChange,
  onResetReport,
}: PoolGroupCleanupStageProps) {
  return (
    <div className="space-y-2.5">
      <FormRow
        label="域名群组管理员"
        error={orgGroupAdminError}
        tip="清理域名群组时必填，免费群组可不选"
      >
        <div className="flex gap-2">
          <FieldSelect
            value={orgGroupAdminId}
            onChange={(e) => onOrgGroupAdminChange(e.target.value)}
            className={selectCls}
          >
            <option value="">-- 可选：域名群组管理员账号 --</option>
            {oauthAccounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name} ({a.email})
              </option>
            ))}
          </FieldSelect>
          <button
            type="button"
            disabled={loadingOrgGroups || !orgGroupAdminId}
            aria-busy={loadingOrgGroups || undefined}
            onClick={() => void onLoadOrgGroups(orgGroupAdminId)}
            className={`${btnSecondaryCls} shrink-0`}
          >
            {loadingOrgGroups ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            )}
            读取群组
          </button>
        </div>
      </FormRow>

      <FormRow
        label="群组邮箱 (选填)"
        error={groupEmailError}
        tip="将从共享盘移出该群组，域名群可删成员"
        extra="收回共享盘权限时会一并移出该群组；自有域名群组可在下方勾选移出成员或删除群组。"
      >
        <div className="space-y-1.5">
          <FieldInput
            value={groupEmail}
            onChange={(e) => {
              onGroupEmailChange(e.target.value);
              onResetReport();
            }}
            placeholder="sa-pool@your-domain.com 或 xxx@googlegroups.com"
            className={`${inputCls} font-mono text-xs`}
          />
          {orgGroups.length > 0 && (
            <ToggleButtonGroup ariaLabel="选用已有组织群组" className="flex flex-wrap gap-1.5">
              {orgGroups.map((g) => (
                <ToggleButton
                  key={g.email}
                  pressed={groupEmail.trim().toLowerCase() === g.email.toLowerCase()}
                  onClick={() => {
                    onGroupEmailChange(g.email);
                    onResetReport();
                  }}
                  className={`rounded-full border px-2 py-0.5 text-[11px] font-mono transition-colors ${
                    groupEmail.trim().toLowerCase() === g.email.toLowerCase()
                      ? 'border-ink-primary bg-surface-subtle text-ink-primary font-medium'
                      : 'border-border-default bg-surface-subtle text-ink-secondary hover:border-border-strong'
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

      {isFreeGroupEmailInput ? (
        <div className="rounded-md border border-border-default bg-surface-subtle/70 px-3 py-2 text-xs text-ink-secondary flex flex-wrap items-center justify-between gap-2">
          <span>
            免费 <code>@googlegroups.com</code> 群组可通过上方「收回共享盘权限」
            从共享盘移出；如需删除群成员请前往网页端。
          </span>
          <a
            href={freeGroupManageUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-1 rounded border border-control-border bg-surface-card px-2 py-1 text-[11px] font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
          >
            打开免费群成员页 <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
          </a>
        </div>
      ) : (
        <div className="flex flex-wrap gap-4 pt-1 text-xs">
          <label className="inline-flex items-center gap-2 cursor-pointer text-ink-secondary">
            <input
              type="checkbox"
              checked={removeOrgMembers}
              onChange={(e) => {
                onRemoveOrgMembersChange(e.target.checked);
                onResetReport();
              }}
            />
            从该域名群组移出本号池 SA 成员（保留群组本身与人类群主）
          </label>
          <label className="inline-flex items-center gap-2 cursor-pointer text-red-700 dark:text-red-400">
            <input
              type="checkbox"
              checked={deleteOrgGroup}
              onChange={(e) => {
                onDeleteOrgGroupChange(e.target.checked);
                onResetReport();
              }}
            />
            同时永久删除该域名群组本身
          </label>
        </div>
      )}
    </div>
  );
}
