import { useId } from 'react';
import { ChevronDown, ChevronRight, ExternalLink } from 'lucide-react';
import {
  CopyButton,
  DisclosureButton,
  Switch,
  ToggleButton,
  ToggleButtonGroup,
  inputCls,
} from '../../../UiPrimitives';
import type { DriveScopeChoice } from '../../oauthScopeHelpers';
import { DRIVE_SCOPE_OPTIONS, RCLONE_LOCAL_REDIRECT_URI } from './editAccountHelpers';
import type { EditAccountBusyAction, EditingAccountState } from './editAccountTypes';

interface OAuthScopeReauthSectionProps {
  editingAcc: EditingAccountState;
  defaultRedirectUri?: string;
  editPermsChanged: boolean;
  hasNoOAuthScopes: boolean;
  busy: EditAccountBusyAction;
  onPatch: (patch: Partial<EditingAccountState>) => void;
  onSelectDriveScope: (scope: DriveScopeChoice) => void;
  onManualReauthExchange: () => void;
}

export function OAuthScopeReauthSection({
  editingAcc,
  defaultRedirectUri,
  editPermsChanged,
  hasNoOAuthScopes,
  busy,
  onPatch,
  onSelectDriveScope,
  onManualReauthExchange,
}: OAuthScopeReauthSectionProps) {
  const advancedReauthId = useId();

  return (
    <div className="mt-3 border-t border-slate-200 dark:border-zinc-800 pt-3 space-y-3">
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
          <span className="rounded-full bg-amber-100 dark:bg-amber-950/70 px-2 py-0.5 text-[11px] font-medium text-amber-800 dark:text-amber-300">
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
          className="inline-flex items-center rounded-lg border border-slate-200 dark:border-zinc-700 bg-surface-card p-0.5 text-xs"
        >
          {DRIVE_SCOPE_OPTIONS.map((opt) => {
            const active = editingAcc.driveScope === opt.key;
            return (
              <ToggleButton
                key={opt.key}
                pressed={active}
                onClick={() => onSelectDriveScope(opt.key)}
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

      <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
        <div>
          <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
            GCP 自动建 SA 权限 <code className="text-[11px] text-ink-muted">(cloud-platform)</code>
          </div>
          <div className="text-[11px] text-ink-muted">
            用于自动创建 GCP 项目、批量签发与清理 Service Account 私钥
          </div>
        </div>
        <Switch
          checked={editingAcc.gcpSaBuilder}
          ariaLabel="GCP 自动建 SA 权限"
          onChange={(v) => onPatch({ gcpSaBuilder: v, reauthUrl: '' })}
        />
      </div>

      <div className="flex items-center justify-between gap-2 border-t border-slate-200/70 dark:border-zinc-800 pt-2.5">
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
          checked={editingAcc.orgGroupAdmin}
          ariaLabel="域名组织群组管理"
          onChange={(v) => onPatch({ orgGroupAdmin: v, reauthUrl: '' })}
        />
      </div>

      {hasNoOAuthScopes && (
        <div className="rounded-md bg-red-50 dark:bg-red-950/40 px-2.5 py-1.5 text-[11px] text-red-600 dark:text-red-300">
          请至少保留一项授权权限，否则无法生成有效的 Google OAuth 链接。
        </div>
      )}

      {editingAcc.reauthUrl && (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-surface-subtle/70 p-3 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs font-semibold text-slate-800 dark:text-zinc-100">
              重新授权链接已生成（完成后将自动原位更新当前账号）
            </span>
            <div className="inline-flex items-center gap-1.5">
              <a
                href={editingAcc.reauthUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex h-7 items-center gap-1 rounded-md bg-blue-600 hover:bg-blue-700 px-2.5 text-xs font-medium text-white shadow-xs transition-colors"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                打开 Google 授权页
              </a>
              <CopyButton text={editingAcc.reauthUrl} label="复制链接" />
            </div>
          </div>
          <div className="truncate rounded bg-surface-card border border-slate-200 dark:border-zinc-800 px-2 py-1 font-mono text-[11px] text-slate-600 dark:text-zinc-300">
            {editingAcc.reauthUrl}
          </div>
          <div className="text-[11px] text-ink-muted">
            打开后确认选中 <b>{editingAcc.email || editingAcc.name}</b>{' '}
            并同意权限；网页回调成功后页面会自动刷新生效。如提示{' '}
            <code className="font-mono">redirect_uri_mismatch</code>{' '}
            或不方便公网回调，可展开下方切为 <code className="font-mono">http://127.0.0.1</code>{' '}
            手动粘贴回调地址栏完成授权。
          </div>
        </div>
      )}

      <div className="border-t border-slate-200/70 dark:border-zinc-800 pt-2">
        <DisclosureButton
          expanded={editingAcc.showAdvancedReauth}
          controlsId={advancedReauthId}
          onClick={() => onPatch({ showAdvancedReauth: !editingAcc.showAdvancedReauth })}
          className="inline-flex items-center gap-1 rounded text-[11px] font-medium text-ink-muted hover:text-blue-600 dark:hover:text-blue-400"
        >
          {editingAcc.showAdvancedReauth ? (
            <>
              <ChevronDown className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>收起自定义回调 / 桌面端手动换取</span>
            </>
          ) : (
            <>
              <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>桌面端 / rclone 客户端（localhost 回调）？展开手动回调设置</span>
            </>
          )}
        </DisclosureButton>
        {editingAcc.showAdvancedReauth && (
          <div
            id={advancedReauthId}
            className="mt-2 space-y-2 rounded-md border border-slate-200 dark:border-zinc-700 bg-surface-card p-2.5"
          >
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-[11px] text-ink-muted">回调 URI：</span>
              <input
                aria-label="回调 URI"
                value={editingAcc.reauthRedirectUri}
                onChange={(e) => onPatch({ reauthRedirectUri: e.target.value, reauthUrl: '' })}
                className={`${inputCls} lg:h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
              />
              <button
                type="button"
                onClick={() =>
                  onPatch({
                    reauthRedirectUri:
                      defaultRedirectUri?.trim() || `${window.location.origin}/api/oauth/callback`,
                    reauthUrl: '',
                  })
                }
                className="h-7 rounded border border-slate-200 dark:border-zinc-700 px-2 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
              >
                默认回调
              </button>
              <button
                type="button"
                onClick={() => onPatch({ reauthRedirectUri: 'http://127.0.0.1', reauthUrl: '' })}
                className="h-7 rounded border border-slate-200 dark:border-zinc-700 px-2 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
              >
                127.0.0.1 本地回调
              </button>
              <button
                type="button"
                onClick={() =>
                  onPatch({ reauthRedirectUri: RCLONE_LOCAL_REDIRECT_URI, reauthUrl: '' })
                }
                className="h-7 rounded border border-slate-200 dark:border-zinc-700 px-2 text-[11px] text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
              >
                rclone 本地回调
              </button>
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <input
                aria-label="手动回调 URL 或授权码"
                value={editingAcc.reauthCallbackInput}
                onChange={(e) => onPatch({ reauthCallbackInput: e.target.value })}
                placeholder="如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=..."
                className={`${inputCls} lg:h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
              />
              <button
                type="button"
                disabled={busy === 'edit_exchange'}
                onClick={onManualReauthExchange}
                className="h-7 rounded-md bg-slate-800 hover:bg-slate-900 dark:bg-zinc-700 dark:hover:bg-zinc-600 px-2.5 text-[11px] font-medium text-white disabled:opacity-50"
              >
                {busy === 'edit_exchange' ? '换取中...' : '手动完成更新'}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
