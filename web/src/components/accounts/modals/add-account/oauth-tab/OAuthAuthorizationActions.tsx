import { ExternalLink } from 'lucide-react';
import { FieldInput, FormRow } from '../../../../ui/FormControls';
import { btnPrimaryCls, btnSecondaryCls, inputCls } from '../../../../ui/styles';
import type { AddAccountBusyState } from '../types';

interface OAuthAuthorizationActionsProps {
  callbackUrlInput: string;
  onCallbackUrlChange: (value: string) => void;
  callbackUrlError?: string;
  busy: AddAccountBusyState;
  isBusy: boolean;
  onOpenOAuth: () => void;
  onExchangeCode: () => void;
}

export function OAuthAuthorizationActions({
  callbackUrlInput,
  onCallbackUrlChange,
  callbackUrlError,
  busy,
  isBusy,
  onOpenOAuth,
  onExchangeCode,
}: OAuthAuthorizationActionsProps) {
  return (
    <>
      <FormRow label="Google 授权" group>
        <button
          type="button"
          disabled={isBusy}
          aria-busy={busy === 'oauth' || undefined}
          onClick={onOpenOAuth}
          className={btnPrimaryCls}
        >
          <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" /> 打开 Google 授权页
        </button>
      </FormRow>
      <FormRow
        label="远程换取 Token"
        tip="远程部署时粘贴完整回调 URL 换取"
        error={callbackUrlError}
      >
        <div className="flex gap-1.5">
          <FieldInput
            value={callbackUrlInput}
            onChange={(e) => onCallbackUrlChange(e.target.value)}
            placeholder="粘贴回调 URL (含 ?code=...) 或授权码"
            className={`${inputCls} font-mono text-xs flex-1`}
          />
          <button
            type="button"
            disabled={isBusy}
            aria-busy={busy === 'exchange' || undefined}
            onClick={onExchangeCode}
            className={btnSecondaryCls}
          >
            换取 Token
          </button>
        </div>
      </FormRow>
    </>
  );
}
