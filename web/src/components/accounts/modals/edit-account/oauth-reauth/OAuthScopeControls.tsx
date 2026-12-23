import { AlertBanner } from '../../../../ui/AlertBanner';
import { Switch } from '../../../../ui/FormControls';
import { ToggleButton, ToggleButtonGroup } from '../../../../ui/ToggleButtonGroup';
import type { DriveScopeChoice } from '../../../oauthScopeHelpers';
import { DRIVE_SCOPE_OPTIONS } from '../editAccountHelpers';
import type { EditingAccountState } from '../editAccountTypes';

interface OAuthScopeControlsProps {
  driveScope: DriveScopeChoice;
  gcpSaBuilder: boolean;
  orgGroupAdmin: boolean;
  editPermsChanged: boolean;
  hasNoOAuthScopes: boolean;
  onPatch: (patch: Partial<EditingAccountState>) => void;
  onSelectDriveScope: (scope: DriveScopeChoice) => void;
}

export function OAuthScopeControls({
  driveScope,
  gcpSaBuilder,
  orgGroupAdmin,
  editPermsChanged,
  hasNoOAuthScopes,
  onPatch,
  onSelectDriveScope,
}: OAuthScopeControlsProps) {
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
            OAuth 授权权限范围
          </div>
          <p className="text-xs text-ink-muted">
            调整权限后点击「保存并生成授权链接」原位重新授权，保留账号 ID 与绑定关系。
          </p>
        </div>
        {editPermsChanged && (
          <span className="rounded-full bg-surface-warning px-2 py-0.5 text-[11px] font-medium text-ink-warning">
            权限已变更 · 需重新授权
          </span>
        )}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
        <span className="text-xs font-medium text-slate-700 dark:text-zinc-300">
          Google Drive 访问
        </span>
        <ToggleButtonGroup
          ariaLabel="Google Drive 访问权限"
          className="inline-flex items-center rounded-lg border border-border-default bg-surface-card p-0.5 text-xs"
        >
          {DRIVE_SCOPE_OPTIONS.map((opt) => {
            const active = driveScope === opt.key;
            return (
              <ToggleButton
                key={opt.key}
                pressed={active}
                onClick={() => onSelectDriveScope(opt.key)}
                className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                  active
                    ? 'bg-surface-accent text-ink-accent'
                    : 'text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                }`}
              >
                {opt.label}
              </ToggleButton>
            );
          })}
        </ToggleButtonGroup>
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-border-subtle pt-2.5">
        <div>
          <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
            GCP 自动建 SA 权限 <code className="text-[11px] text-ink-muted">(cloud-platform)</code>
          </div>
          <div className="text-[11px] text-ink-muted">
            用于自动创建 GCP 项目、批量签发与清理 Service Account 私钥
          </div>
        </div>
        <Switch
          checked={gcpSaBuilder}
          ariaLabel="GCP 自动建 SA 权限"
          onChange={(v) => onPatch({ gcpSaBuilder: v, reauthUrl: '' })}
        />
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-border-subtle pt-2.5">
        <div>
          <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
            域名组织群组管理{' '}
            <code className="text-[11px] text-ink-muted">(Cloud Identity / Directory)</code>
          </div>
          <div className="text-[11px] text-ink-muted">
            仅 Cloud Identity / Workspace 域名管理员账号需要开启
          </div>
        </div>
        <Switch
          checked={orgGroupAdmin}
          ariaLabel="域名组织群组管理"
          onChange={(v) => onPatch({ orgGroupAdmin: v, reauthUrl: '' })}
        />
      </div>

      {hasNoOAuthScopes && (
        <AlertBanner variant="danger" compact>
          请至少保留一项授权权限，否则无法生成有效的 Google OAuth 链接。
        </AlertBanner>
      )}
    </>
  );
}
