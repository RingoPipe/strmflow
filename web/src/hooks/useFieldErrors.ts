import type React from 'react';
import { useCallback, useEffect, useState } from 'react';

export type FieldErrors<K extends string = string> = Partial<Record<K, string>>;

function normalizeFieldErrors<K extends string>(
  raw: Partial<Record<K, string | undefined | null | false>>
): FieldErrors<K> {
  const next: FieldErrors<K> = {};
  for (const [key, value] of Object.entries(raw)) {
    if (typeof value === 'string' && value.length > 0) {
      next[key as K] = value;
    }
  }
  return next;
}

export function focusFirstInvalidControl(container?: ParentNode | null): boolean {
  if (typeof document === 'undefined') return false;
  const root: ParentNode = container ?? document.querySelector('[role="dialog"]') ?? document;
  const firstInvalid = root.querySelector<HTMLElement>('[aria-invalid="true"]:not([disabled])');
  if (firstInvalid && typeof firstInvalid.focus === 'function') {
    firstInvalid.focus();
    return true;
  }
  return false;
}

export function useFieldErrors<K extends string = string>(
  containerRef?: React.RefObject<HTMLElement | null>
) {
  const [errors, setErrorsState] = useState<FieldErrors<K>>({});
  const [focusTick, setFocusTick] = useState(0);

  useEffect(() => {
    if (focusTick === 0) return;
    focusFirstInvalidControl(containerRef?.current);
  }, [focusTick, containerRef]);

  const setErrors = useCallback(
    (raw: Partial<Record<K, string | undefined | null | false>>, options?: { focus?: boolean }) => {
      const normalized = normalizeFieldErrors(raw);
      setErrorsState(normalized);
      if (options?.focus && Object.keys(normalized).length > 0) {
        setFocusTick((t) => t + 1);
      }
      return normalized;
    },
    []
  );

  const validate = useCallback(
    (
      rawOrBuilder:
        | Partial<Record<K, string | undefined | null | false>>
        | (() => Partial<Record<K, string | undefined | null | false>>)
    ): boolean => {
      const raw = typeof rawOrBuilder === 'function' ? rawOrBuilder() : rawOrBuilder;
      const normalized = normalizeFieldErrors(raw);
      const hasAny = Object.keys(normalized).length > 0;
      setErrorsState(normalized);
      if (hasAny) {
        setFocusTick((t) => t + 1);
      }
      return !hasAny;
    },
    []
  );

  const clearError = useCallback((field: K) => {
    setErrorsState((prev) => {
      if (!(field in prev)) return prev;
      const next = { ...prev };
      delete next[field];
      return next;
    });
  }, []);

  const clearErrors = useCallback((...fields: K[]) => {
    if (fields.length === 0) return;
    setErrorsState((prev) => {
      let changed = false;
      const next = { ...prev };
      for (const field of fields) {
        if (field in next) {
          delete next[field];
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, []);

  const clearAll = useCallback(() => {
    setErrorsState((prev) => (Object.keys(prev).length === 0 ? prev : {}));
  }, []);

  const pruneChanged = useCallback(<T extends object>(prevItem: T, nextItem: T) => {
    setErrorsState((prev) => {
      const keys = Object.keys(prev) as K[];
      if (keys.length === 0) return prev;
      const prevRecord = prevItem as Record<string, unknown>;
      const nextRecord = nextItem as Record<string, unknown>;
      let changed = false;
      const remaining: FieldErrors<K> = {};
      for (const key of keys) {
        if (prevRecord[key] !== nextRecord[key]) {
          changed = true;
        } else {
          remaining[key] = prev[key];
        }
      }
      return changed ? remaining : prev;
    });
  }, []);

  const hasErrors = Object.keys(errors).length > 0;

  return {
    errors,
    hasErrors,
    setErrors,
    validate,
    clearError,
    clearField: clearError,
    clearErrors,
    clearAll,
    pruneChanged,
  };
}
