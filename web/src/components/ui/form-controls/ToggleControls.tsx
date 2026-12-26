/// <reference types="vite/client" />
import React, { forwardRef, useEffect, useId, useState } from 'react';
import { useFormField } from '../formFieldContext';
import { mergeDescribedBy } from './shared';

export interface CheckboxProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'type'> {
  label?: React.ReactNode;
  wrapperClassName?: string;
  onWrapperClick?: React.MouseEventHandler<HTMLLabelElement>;
}

export const Checkbox = forwardRef<HTMLInputElement, CheckboxProps>(function Checkbox(
  {
    id,
    label,
    className,
    wrapperClassName,
    onWrapperClick,
    disabled,
    'aria-describedby': ariaDescribedBy,
    'aria-invalid': ariaInvalid,
    'aria-required': ariaRequired,
    ...rest
  },
  ref
) {
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  const resolvedDescribedBy = mergeDescribedBy(ariaDescribedBy, field?.errorId, field?.hintId);
  const resolvedInvalid = ariaInvalid ?? (field?.invalid ? true : undefined);
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);

  return (
    <label
      onClick={onWrapperClick}
      className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 shrink-0 select-none ${
        disabled ? 'cursor-not-allowed' : 'cursor-pointer'
      }${wrapperClassName ? ` ${wrapperClassName}` : ''}`}
    >
      <input
        ref={ref}
        id={resolvedId}
        type="checkbox"
        disabled={disabled}
        aria-describedby={resolvedDescribedBy}
        aria-invalid={resolvedInvalid}
        aria-required={resolvedRequired}
        className={`h-4 w-4 rounded border-control-border accent-emerald-600 dark:accent-emerald-400 text-ink-success disabled:opacity-30${
          className ? ` ${className}` : ''
        }`}
        {...rest}
      />
      {label !== undefined && <span>{label}</span>}
    </label>
  );
});

export function Switch({
  checked,
  onChange,
  label,
  disabled = false,
  ariaLabel,
  ariaLabelledBy,
  ariaDescribedBy,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label?: string;
  disabled?: boolean;
  ariaLabel?: string;
  ariaLabelledBy?: string;
  ariaDescribedBy?: string;
}) {
  const field = useFormField();
  const localLabelId = useId();
  const bindRowControl = Boolean(field && !field.group && !ariaLabel && !ariaLabelledBy);
  const isInvalid = Boolean(bindRowControl && field?.invalid);
  const labelledBy = ariaLabel
    ? ariaLabelledBy
    : ariaLabelledBy
      ? label
        ? `${ariaLabelledBy} ${localLabelId}`
        : ariaLabelledBy
      : bindRowControl && label
        ? `${field!.labelId} ${localLabelId}`
        : label
          ? localLabelId
          : bindRowControl
            ? field!.labelId
            : undefined;
  const describedBy = mergeDescribedBy(
    ariaDescribedBy,
    bindRowControl ? field!.errorId : undefined,
    bindRowControl ? field!.hintId : undefined
  );
  const hasAccessibleName = Boolean(
    label || ariaLabel || ariaLabelledBy || (field && !field.group)
  );

  useEffect(() => {
    if (import.meta.env.DEV && !hasAccessibleName) {
      console.warn(
        'Switch rendered without an accessible name. Provide `label`, `ariaLabel`, `ariaLabelledBy`, or render inside a non-group `FormRow`/`FormField`.'
      );
    }
  }, [hasAccessibleName]);

  const [hasToggled, setHasToggled] = useState(false);
  const handleToggle = () => {
    if (disabled) return;
    setHasToggled(true);
    onChange(!checked);
  };

  return (
    <label
      className={`inline-flex items-center gap-2 select-none ${
        disabled ? 'cursor-not-allowed opacity-55' : 'cursor-pointer'
      }`}
    >
      <button
        type="button"
        role="switch"
        disabled={disabled}
        id={bindRowControl ? field!.controlId : undefined}
        aria-checked={checked}
        aria-label={ariaLabel}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        aria-invalid={isInvalid ? true : undefined}
        aria-required={bindRowControl && field?.required ? true : undefined}
        onClick={handleToggle}
        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-9 shrink-0 rounded-full disabled:cursor-not-allowed"
      >
        <span
          aria-hidden="true"
          className={`relative inline-flex h-5 w-9 shrink-0 rounded-full border-2 transition-colors duration-200 ${
            isInvalid ? 'border-red-500 dark:border-red-400' : 'border-transparent'
          } ${checked ? 'bg-surface-accent' : 'bg-control-track-off'}`}
        >
          <span
            className={`pointer-events-none inline-block h-4 w-4 transform rounded-full transition-transform duration-200 ease-[var(--ease-spring)] ${
              checked ? 'translate-x-4 bg-ink-accent' : 'translate-x-0 bg-white'
            } ${hasToggled ? (checked ? 'switch-thumb-jelly-on' : 'switch-thumb-jelly-off') : ''}`}
          />
        </span>
      </button>
      {label && (
        <span id={localLabelId} className="text-[13px] text-ink-secondary">
          {label}
        </span>
      )}
    </label>
  );
}
