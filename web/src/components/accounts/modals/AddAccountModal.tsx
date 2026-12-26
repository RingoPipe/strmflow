import { useId } from 'react';
import { Modal } from '../../ui/Modal';
import { TabPanel, UnderlineTabs } from '../../ui/UnderlineTabs';
import { ADD_ACCOUNT_TABS } from './add-account/addAccountHelpers';
import { ManualTokenTabPanel } from './add-account/ManualTokenTabPanel';
import { OAuthTabPanel } from './add-account/OAuthTabPanel';
import { RcloneImportTabPanel } from './add-account/RcloneImportTabPanel';
import type { AddAccountModalProps } from './add-account/types';
import { useAddAccountModal } from './add-account/useAddAccountModal';

export function AddAccountModal(props: AddAccountModalProps) {
  const {
    oauthAccounts,
    addTab,
    setAddTab,
    busy,
    isBusy,
    isDirty,
    submitError,
    oauthErrors,
    rcloneErrors,
    manualErrors,
    draft,
    setDraft,
    addPerms,
    handlePermsChange,
    callbackUrlInput,
    setCallbackUrlInput,
    rcloneConf,
    setRcloneConf,
    rcloneReadonly,
    setRcloneReadonly,
    rcloneAutoDrives,
    setRcloneAutoDrives,
    manualAcc,
    setManualAcc,
    handleOpenOAuth,
    handleExchangeCode,
    handleImportRclone,
    handleSaveManual,
  } = useAddAccountModal(props);
  const tabsPrefix = useId();

  return (
    <Modal
      open={props.open ?? true}
      title="添加 Google 账号凭证"
      widthCls="max-w-2xl"
      heightCls="sm:sf-modal-h-580"
      dirty={isDirty}
      busy={isBusy}
      error={submitError || undefined}
      subheader={
        <UnderlineTabs
          ariaLabel="添加 Google 账号方式"
          idPrefix={tabsPrefix}
          tabs={ADD_ACCOUNT_TABS}
          active={addTab}
          onChange={setAddTab}
        />
      }
      onClose={() => !isBusy && props.onClose()}
    >
      <TabPanel id={`${tabsPrefix}-panel-${addTab}`} labelledBy={`${tabsPrefix}-tab-${addTab}`}>
        {addTab === 'oauth' && (
          <OAuthTabPanel
            oauthAccounts={oauthAccounts}
            defaultOAuthRedirectUri={props.config.server.oauth_redirect_uri}
            draft={draft}
            onDraftChange={setDraft}
            perms={addPerms}
            onPermsChange={handlePermsChange}
            callbackUrlInput={callbackUrlInput}
            onCallbackUrlChange={setCallbackUrlInput}
            fieldErrors={oauthErrors}
            busy={busy}
            isBusy={isBusy}
            onOpenOAuth={handleOpenOAuth}
            onExchangeCode={handleExchangeCode}
          />
        )}

        {addTab === 'rclone' && (
          <RcloneImportTabPanel
            rcloneConf={rcloneConf}
            onRcloneConfChange={setRcloneConf}
            rcloneReadonly={rcloneReadonly}
            onRcloneReadonlyChange={setRcloneReadonly}
            rcloneAutoDrives={rcloneAutoDrives}
            onRcloneAutoDrivesChange={setRcloneAutoDrives}
            fieldErrors={rcloneErrors}
            isBusy={isBusy}
            onSubmit={handleImportRclone}
          />
        )}

        {addTab === 'manual' && (
          <ManualTokenTabPanel
            manualAcc={manualAcc}
            onChange={setManualAcc}
            fieldErrors={manualErrors}
            isBusy={isBusy}
            onSubmit={handleSaveManual}
          />
        )}
      </TabPanel>
    </Modal>
  );
}
