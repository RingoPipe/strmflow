import { isAbortError, isUnauthorizedError } from '../../api/client';
import { getErrorMessage } from '../../utils/error';
import type { ConfigArrayModalState, FieldValidationErrors } from './types';

export function normalizeFieldErrors(
  raw: Partial<Record<string, string | undefined>>
): FieldValidationErrors {
  const next: FieldValidationErrors = {};
  for (const [key, value] of Object.entries(raw)) {
    if (value) {
      next[key] = value;
    }
  }
  return next;
}

export function pruneChangedFieldErrors<T>(
  prevErrors: FieldValidationErrors,
  prevItem: T,
  nextItem: T
): FieldValidationErrors {
  const keys = Object.keys(prevErrors);
  if (keys.length === 0) return prevErrors;
  const prevRecord = prevItem as Record<string, unknown>;
  const nextRecord = nextItem as Record<string, unknown>;
  let changed = false;
  const remaining: FieldValidationErrors = {};
  for (const key of keys) {
    if (prevRecord[key] !== nextRecord[key]) {
      changed = true;
    } else {
      remaining[key] = prevErrors[key];
    }
  }
  return changed ? remaining : prevErrors;
}

export interface ValidationOutcome {
  valid: boolean;
  fieldErrors: FieldValidationErrors | null;
  errorMessage: string | null;
}

export function validateConfigArrayItem<T>(
  item: T,
  isEditing: boolean,
  validateFields?: (item: T, isEditing: boolean) => Partial<Record<string, string | undefined>>,
  validate?: (item: T, isEditing: boolean) => string | null | undefined
): ValidationOutcome {
  if (validateFields) {
    const nextErrors = normalizeFieldErrors(validateFields(item, isEditing));
    if (Object.keys(nextErrors).length > 0) {
      const validationError = validate ? (validate(item, isEditing) ?? null) : null;
      return {
        valid: false,
        fieldErrors: nextErrors,
        errorMessage: validationError,
      };
    }
  }

  if (validate) {
    const validationError = validate(item, isEditing);
    if (validationError) {
      return {
        valid: false,
        fieldErrors: null,
        errorMessage: validationError,
      };
    }
  }

  return {
    valid: true,
    fieldErrors: null,
    errorMessage: null,
  };
}

export function applyModalSaveToList<T>(items: T[], current: ConfigArrayModalState<T>): T[] {
  const nextList = [...items];
  if (current.idx >= 0 && current.idx < items.length) {
    nextList[current.idx] = current.item;
  } else {
    nextList.push(current.item);
  }
  return nextList;
}

export function removeListItemAt<T>(items: T[], idx: number): T[] {
  return items.filter((_, i) => i !== idx);
}

export function handleConfigArraySaveError(
  error: unknown,
  onError?: (message: string) => void
): false {
  if (isAbortError(error) || isUnauthorizedError(error)) {
    return false;
  }
  if (onError) {
    onError(getErrorMessage(error));
    return false;
  }
  throw error;
}
