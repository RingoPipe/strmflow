import { accountsApi } from '../../../api/accounts';
import { notify } from '../../../stores/toastStore';
import type { SaCleanupReport } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import type { ConfirmFn } from '../../ui/confirmContext';
import {
  buildDirectExecuteConfirmOptions,
  getDirectCleanupExecuteNotification,
} from './saCleanupExecutionHelpers';
import { buildDirectCleanupRequest } from './saCleanupHelpers';
import type { DirectCleanupRequestInput, SaCleanupBusyMode } from './types';

export type DirectCleanupRequestBase = Omit<DirectCleanupRequestInput, 'dryRun'>;

export interface ExecuteDirectPreviewParams {
  requestBase: DirectCleanupRequestBase;
  setBusy: (mode: SaCleanupBusyMode) => void;
  setReport: (report: SaCleanupReport | null) => void;
}

export async function executeDirectPreview({
  requestBase,
  setBusy,
  setReport,
}: ExecuteDirectPreviewParams): Promise<void> {
  setBusy('preview');
  try {
    const rep = await accountsApi.cleanupSaProvision(
      buildDirectCleanupRequest({ ...requestBase, dryRun: true })
    );
    setReport(rep);
  } catch (e: unknown) {
    notify('error', getErrorMessage(e, '清理预览失败'));
  } finally {
    setBusy('');
  }
}

export interface ExecuteDirectCleanupParams {
  requestBase: DirectCleanupRequestBase;
  confirmDialog: ConfirmFn;
  setBusy: (mode: SaCleanupBusyMode) => void;
  setReport: (report: SaCleanupReport | null) => void;
  onCleaned: () => Promise<void>;
}

export async function executeDirectCleanup({
  requestBase,
  confirmDialog,
  setBusy,
  setReport,
  onCleaned,
}: ExecuteDirectCleanupParams): Promise<void> {
  if (!(await confirmDialog(buildDirectExecuteConfirmOptions(requestBase.selectedSas.length)))) {
    return;
  }
  setBusy('execute');
  try {
    const rep = await accountsApi.cleanupSaProvision(
      buildDirectCleanupRequest({ ...requestBase, dryRun: false })
    );
    setReport(rep);
    notify('success', getDirectCleanupExecuteNotification(rep));
    await onCleaned();
  } catch (e: unknown) {
    notify('error', getErrorMessage(e, '执行联动清理失败'));
  } finally {
    setBusy('');
  }
}
