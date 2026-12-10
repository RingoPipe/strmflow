import { useId } from 'react';
import { FormRow, Switch, ToggleButton, ToggleButtonGroup } from '../../../UiPrimitives';
import { buildCustomOAuthScopes, type OAuthPermSelection } from '../../oauthScopeHelpers';
import { DRIVE_SCOPE_OPTIONS } from './addAccountHelpers';

interface OAuthScopeSelectorProps {
  perms: OAuthPermSelection;
  onChange: (next: OAuthPermSelection) => void;
}

export function OAuthScopeSelector({ perms, onChange }: OAuthScopeSelectorProps) {
  const baseId = useId();
  const gcpLabelId = `${baseId}-gcp-sa-label`;
  const gcpDescId = `${baseId}-gcp-sa-desc`;
  const orgLabelId = `${baseId}-org-group-label`;
  const orgDescId = `${baseId}-org-group-desc`;

  return (
    <FormRow
      label="授权范围"
      tip="按需勾选 Drive 读写与 GCP 权限"
      extra="拉树选只读，加人或去重选读写，建号开启 GCP 权限。"
      group
    >
      <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 p-3 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-xs font-medium text-slate-700 dark:text-zinc-300">
            Google Drive 访问
          </span>
          <ToggleButtonGroup
            ariaLabel="Google Drive 访问权限"
            className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-0.5 text-xs"
          >
            {DRIVE_SCOPE_OPTIONS.map((opt) => {
              const active = perms.driveScope === opt.key;
              return (
                <ToggleButton
                  key={opt.key}
                  pressed={active}
                  onClick={() => onChange({ ...perms, driveScope: opt.key })}
                  className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                    active
                      ? 'bg-blue-600 text-white shadow-xs'
                      : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-100 dark:hover:bg-zinc-800'
                  }`}
                >
                  {opt.label}
                </ToggleButton>
              );
            })}
          </ToggleButtonGroup>
        </div>

        <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
          <div>
            <div id={gcpLabelId} className="text-xs font-medium text-slate-700 dark:text-zinc-300">
              GCP 自动建 SA 权限{' '}
              <code className="text-[11px] text-ink-muted">(cloud-platform)</code>
            </div>
            <div id={gcpDescId} className="text-[11px] text-ink-muted">
              自动创建 GCP 项目、批量签发与清理 Service Account 私钥
            </div>
          </div>
          <Switch
            checked={perms.gcpSaBuilder}
            onChange={(v) => onChange({ ...perms, gcpSaBuilder: v })}
            ariaLabelledBy={gcpLabelId}
            ariaDescribedBy={gcpDescId}
          />
        </div>

        <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2">
          <div>
            <div id={orgLabelId} className="text-xs font-medium text-slate-700 dark:text-zinc-300">
              域名组织群组管理{' '}
              <code className="text-[11px] text-ink-muted">(Cloud Identity / Directory)</code>
            </div>
            <div id={orgDescId} className="text-[11px] text-ink-muted">
              仅 Cloud Identity / Workspace 域名管理员账号需要开启
            </div>
          </div>
          <Switch
            checked={perms.orgGroupAdmin}
            onChange={(v) => onChange({ ...perms, orgGroupAdmin: v })}
            ariaLabelledBy={orgLabelId}
            ariaDescribedBy={orgDescId}
          />
        </div>

        {buildCustomOAuthScopes(perms).length === 0 && (
          <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
            请至少选择一项授权权限后再点击生成授权链接。
          </div>
        )}
      </div>
    </FormRow>
  );
}
