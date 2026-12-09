import { DirectSaCleanupView } from './sa-cleanup/DirectSaCleanupView';
import { PoolCleanupView } from './sa-cleanup/PoolCleanupView';
import {
  useSaCleanupState,
  type SaCleanupFlowLayoutParts,
  type SaCleanupFlowProps,
} from './sa-cleanup/useSaCleanupState';

export type { SaCleanupFlowLayoutParts, SaCleanupFlowProps };

export function SaCleanupFlow(props: SaCleanupFlowProps) {
  const ctrl = useSaCleanupState(props);
  const content = ctrl.isPoolMode ? (
    <PoolCleanupView ctrl={ctrl} />
  ) : (
    <DirectSaCleanupView ctrl={ctrl} />
  );

  if (props.renderLayout) {
    return (
      <>
        {props.renderLayout({
          content,
          busy: ctrl.busy,
          report: ctrl.report,
          handlePreview: ctrl.handlePreview,
          handleExecute: ctrl.handleExecute,
        })}
      </>
    );
  }
  return content;
}
