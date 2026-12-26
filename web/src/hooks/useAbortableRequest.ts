import { useCallback, useEffect, useRef, useState } from 'react';
import { isAbortError } from '../api/client';

export interface UseAbortableRequestOptions {
  initialLoading?: boolean;
}

export interface UseAbortableRequestHandlers<T> {
  onSuccess?: (data: T) => void;
  onError?: (err: unknown) => void;
  onFinally?: () => void;
}

export interface UseAbortableRequestResult {
  loading: boolean;
  run: <T>(
    requestFn: (signal: AbortSignal) => Promise<T>,
    handlers?: UseAbortableRequestHandlers<T>
  ) => Promise<T | undefined>;
  cancel: () => void;
}

export function useAbortableRequest(
  options?: UseAbortableRequestOptions
): UseAbortableRequestResult {
  const [loading, setLoading] = useState(options?.initialLoading ?? false);
  const controllerRef = useRef<AbortController | null>(null);
  const seqRef = useRef(0);
  const mountedRef = useRef(true);

  const cancel = useCallback(() => {
    seqRef.current += 1;
    if (controllerRef.current) {
      controllerRef.current.abort();
      controllerRef.current = null;
    }
    if (mountedRef.current) {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      seqRef.current += 1;
      if (controllerRef.current) {
        controllerRef.current.abort();
        controllerRef.current = null;
      }
    };
  }, []);

  const run = useCallback(
    async <T>(
      requestFn: (signal: AbortSignal) => Promise<T>,
      handlers?: UseAbortableRequestHandlers<T>
    ): Promise<T | undefined> => {
      if (!mountedRef.current) {
        return undefined;
      }
      const seq = ++seqRef.current;
      if (controllerRef.current) {
        controllerRef.current.abort();
      }
      const controller = new AbortController();
      controllerRef.current = controller;

      if (mountedRef.current) {
        setLoading(true);
      }

      try {
        const data = await requestFn(controller.signal);
        if (!mountedRef.current || seq !== seqRef.current || controller.signal.aborted) {
          return undefined;
        }
        handlers?.onSuccess?.(data);
        return data;
      } catch (err: unknown) {
        if (
          !mountedRef.current ||
          seq !== seqRef.current ||
          controller.signal.aborted ||
          isAbortError(err)
        ) {
          return undefined;
        }
        handlers?.onError?.(err);
        return undefined;
      } finally {
        if (controllerRef.current === controller) {
          controllerRef.current = null;
        }
        if (mountedRef.current && seq === seqRef.current) {
          setLoading(false);
          handlers?.onFinally?.();
        }
      }
    },
    []
  );

  return { loading, run, cancel };
}
