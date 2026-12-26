import { useEffect, useMemo, useRef, useState } from 'react';
import { accountsApi } from '../../../api/accounts';
import { refreshAccountsDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import type { SaProvisionRunReport } from '../../../types/accounts';
import { getErrorMessage } from '../../../utils/error';
import { isGcpApiDisabledError } from '../gcpApiHelpers';
import {
  buildSaProvisionRequest,
  formatRunButtonLabel,
  getSaProvisionFieldErrors,
  validateSaProvisionInput,
  type SaProvisionFieldKey,
  type SaProvisionRequestInput,
} from './saProvisionHelpers';

interface UseSaProvisionExecutionParams {
  input: SaProvisionRequestInput;
  validateFields: (
    build: () => Partial<Record<SaProvisionFieldKey, string | undefined>>
  ) => boolean;
  setGcpApiError: (msg: string) => void;
}

export function useSaProvisionExecution({
  input,
  validateFields,
  setGcpApiError,
}: UseSaProvisionExecutionParams) {
  const [running, setRunning] = useState(false);
  const [report, setReport] = useState<SaProvisionRunReport | null>(null);
  const mountedRef = useRef(true);
  const runningRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleRun = async () => {
    if (runningRef.current) return;
    const ok = validateFields(() => getSaProvisionFieldErrors(input));
    const validationError = validateSaProvisionInput(input);
    if (!ok || validationError) {
      if (validationError) notify('error', validationError);
      return;
    }

    runningRef.current = true;
    setRunning(true);
    setReport(null);
    try {
      const payload = buildSaProvisionRequest(input);
      const res = await accountsApi.runSaProvision(payload);
      if (!mountedRef.current) return;
      setReport(res);
      const disabledErr = res.errors.find((err) => isGcpApiDisabledError(err));
      if (disabledErr) {
        setGcpApiError(disabledErr);
      }
      await refreshAccountsDomain();
      if (!mountedRef.current) return;
      if (res.errors.length === 0) {
        notify('success', '全自动 SA 签发/授权流程执行完成');
      } else {
        notify('info', `任务已结束，共 ${res.errors.length} 条告警或错误，请查看下方回执`);
      }
    } catch (e: unknown) {
      if (!mountedRef.current) return;
      const msg = getErrorMessage(e, '执行失败');
      if (isGcpApiDisabledError(msg)) {
        setGcpApiError(msg);
      }
      notify('error', msg);
    } finally {
      runningRef.current = false;
      if (mountedRef.current) {
        setRunning(false);
      }
    }
  };

  const runButtonLabel = useMemo(
    () =>
      formatRunButtonLabel({
        running,
        sourceMode: input.sourceMode,
        saCount: input.saCount,
        authMode: input.authMode,
        driveAdminAccountId: input.driveAdminAccountId,
        selectedDriveCount: input.selectedDriveIds.length,
      }),
    [
      running,
      input.sourceMode,
      input.saCount,
      input.authMode,
      input.driveAdminAccountId,
      input.selectedDriveIds.length,
    ]
  );

  return {
    running,
    report,
    runButtonLabel,
    handleRun,
  };
}
