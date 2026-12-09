import { ExternalLink } from 'lucide-react';
import { btnPrimaryCls, btnSecondaryCls } from '../../../UiPrimitives';
import type { EditAccountBusyAction, EditingAccountState } from './editAccountTypes';

interface EditAccountFooterProps {
  authType: EditingAccountState['auth_type'];
  reauthUrl: string;
  editPermsChanged: boolean;
  busy: EditAccountBusyAction;
  isBusy: boolean;
  onClose: () => void;
  onSaveEdit: () => void;
  onSaveAndGenerateReauth: () => void;
}

export function EditAccountFooter({
  authType,
  reauthUrl,
  editPermsChanged,
  busy,
  isBusy,
  onClose,
  onSaveEdit,
  onSaveAndGenerateReauth,
}: EditAccountFooterProps) {
  return (
    <>
      <button type="button" disabled={isBusy} onClick={onClose} className={btnSecondaryCls}>
        {reauthUrl ? '关闭' : '取消'}
      </button>
      {authType === 'oauth' && !editPermsChanged && (
        <button
          type="button"
          disabled={isBusy}
          onClick={onSaveAndGenerateReauth}
          className={btnSecondaryCls}
          title="沿用当前勾选权限生成 Google 重新授权链接（可用于刷新过期令牌）"
        >
          <ExternalLink className="h-3.5 w-3.5" />
          {busy === 'edit_reauth' ? '生成中...' : '重新授权'}
        </button>
      )}
      {authType === 'oauth' && editPermsChanged ? (
        <button
          type="button"
          disabled={
            busy === 'edit_reauth' || busy === 'edit_exchange' || busy === 'edit_drive_roles'
          }
          onClick={onSaveAndGenerateReauth}
          className={btnPrimaryCls}
        >
          <ExternalLink className="h-3.5 w-3.5" />
          {busy === 'edit_reauth' ? '生成授权链接...' : '保存并生成授权链接'}
        </button>
      ) : (
        <button type="button" disabled={isBusy} onClick={onSaveEdit} className={btnPrimaryCls}>
          {busy === 'edit' ? '保存中...' : '保存修改'}
        </button>
      )}
    </>
  );
}
