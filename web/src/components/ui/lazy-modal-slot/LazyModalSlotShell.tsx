import { Fragment, Suspense, useCallback, useState } from 'react';
import type { ComponentType } from 'react';
import { DelayedModalLoadingShell } from './DelayedModalLoadingShell';
import { DEFAULT_CONTEXT_DESCRIPTION, DEFAULT_LOADING_DELAY_MS } from './lazyModalSlotHelpers';
import { LocalModalErrorBoundary } from './LocalModalErrorBoundary';
import type { LazyModalSlotProps } from './types';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function LazyModalSlot<T extends ComponentType<any>>({
  loader,
  open,
  label,
  onClose,
  contextDescription = DEFAULT_CONTEXT_DESCRIPTION,
  loadingDelayMs = DEFAULT_LOADING_DELAY_MS,
  render,
}: LazyModalSlotProps<T>) {
  const [retryNonce, setRetryNonce] = useState(0);

  const handleError = useCallback(() => {
    loader.reset();
  }, [loader]);

  const handleRetry = useCallback(() => {
    loader.reset();
    setRetryNonce((n) => n + 1);
  }, [loader]);

  const LazyModal = loader.getComponent();

  return (
    <LocalModalErrorBoundary
      open={open}
      label={label}
      contextDescription={contextDescription}
      onClose={onClose}
      onError={handleError}
      onRetry={handleRetry}
    >
      <Suspense
        fallback={
          <DelayedModalLoadingShell
            open={open}
            label={label}
            delayMs={loadingDelayMs}
            onClose={onClose}
          />
        }
      >
        <Fragment key={retryNonce}>{render(LazyModal)}</Fragment>
      </Suspense>
    </LocalModalErrorBoundary>
  );
}
