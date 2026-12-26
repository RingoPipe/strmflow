import { useId } from 'react';
import { CollapsiblePanel, DisclosureChevron } from '../../../../ui/CollapsiblePanel';
import { DisclosureButton } from '../../../../ui/DisclosureButton';
import { inputCls } from '../../../../ui/styles';
import { RCLONE_LOCAL_REDIRECT_URI } from '../editAccountHelpers';
import type { EditAccountBusyAction, EditingAccountState } from '../editAccountTypes';

interface AdvancedReauthPanelProps {
  showAdvancedReauth: boolean;
  reauthRedirectUri: string;
  reauthCallbackInput: string;
  defaultRedirectUri?: string;
  busy: EditAccountBusyAction;
  onPatch: (patch: Partial<EditingAccountState>) => void;
  onManualReauthExchange: () => void;
}

export function AdvancedReauthPanel({
  showAdvancedReauth,
  reauthRedirectUri,
  reauthCallbackInput,
  defaultRedirectUri,
  busy,
  onPatch,
  onManualReauthExchange,
}: AdvancedReauthPanelProps) {
  const advancedReauthId = useId();

  return (
    <div className="border-t border-border-subtle pt-2">
      <DisclosureButton
        expanded={showAdvancedReauth}
        controlsId={advancedReauthId}
        onClick={() => onPatch({ showAdvancedReauth: !showAdvancedReauth })}
        className="inline-flex items-center gap-1 rounded text-[11px] font-medium text-ink-muted hover:text-ink-primary transition-colors"
      >
        <DisclosureChevron expanded={showAdvancedReauth} sizeCls="h-3.5 w-3.5" />
        <span>
          {showAdvancedReauth
            ? '收起自定义回调 / 桌面端手动换取'
            : '桌面端 / rclone 客户端（localhost 回调）？展开手动回调设置'}
        </span>
      </DisclosureButton>
      <CollapsiblePanel open={showAdvancedReauth} id={advancedReauthId}>
        <div className="mt-2 space-y-2 rounded-md border border-border-default bg-surface-card p-2.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-[11px] text-ink-muted">回调 URI：</span>
            <input
              aria-label="回调 URI"
              value={reauthRedirectUri}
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
              className="h-7 rounded border border-border-default px-2 text-[11px] text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
            >
              默认回调
            </button>
            <button
              type="button"
              onClick={() => onPatch({ reauthRedirectUri: 'http://127.0.0.1', reauthUrl: '' })}
              className="h-7 rounded border border-border-default px-2 text-[11px] text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
            >
              127.0.0.1 本地回调
            </button>
            <button
              type="button"
              onClick={() =>
                onPatch({ reauthRedirectUri: RCLONE_LOCAL_REDIRECT_URI, reauthUrl: '' })
              }
              className="h-7 rounded border border-border-default px-2 text-[11px] text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
            >
              rclone 本地回调
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <input
              aria-label="手动回调 URL 或授权码"
              value={reauthCallbackInput}
              onChange={(e) => onPatch({ reauthCallbackInput: e.target.value })}
              placeholder="如回调页无法自动跳回，粘贴浏览器地址栏完整 URL 或 code=..."
              className={`${inputCls} lg:h-7 flex-1 min-w-[200px] py-0.5 font-mono text-[11px]`}
            />
            <button
              type="button"
              disabled={busy === 'edit_exchange'}
              aria-busy={busy === 'edit_exchange' || undefined}
              onClick={onManualReauthExchange}
              className="h-7 rounded-md border sf-btn-primary px-2.5 text-[11px] font-medium disabled:opacity-50"
            >
              {busy === 'edit_exchange' ? '换取中...' : '手动完成更新'}
            </button>
          </div>
        </div>
      </CollapsiblePanel>
    </div>
  );
}
