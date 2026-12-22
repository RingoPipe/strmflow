/// <reference types="vite/client" />
import React, { createContext, forwardRef, useContext, useEffect, useId, useRef } from 'react';
import { AlertCircle, Search, X } from 'lucide-react';
import {
  inputCls,
  inputCompactCls,
  selectCls,
  selectCompactCls,
  selectInlineCls,
  textareaCls,
} from './styles';
import { Tooltip } from './Tooltip';

export interface FormFieldContextValue {
  controlId: string;
  labelId: string;
  hintId?: string;
  errorId?: string;
  invalid?: boolean;
  required?: boolean;
  group?: boolean;
}

const errorBorderCls =
  '!border-red-500 dark:!border-red-500 hover:!border-red-500 dark:hover:!border-red-400 focus:!border-red-600 dark:focus:!border-red-400 focus-visible:outline-focus-ring-danger';

function mergeDescribedBy(...ids: (string | undefined)[]): string | undefined {
  const unique: string[] = [];
  for (const id of ids) {
    if (!id) continue;
    for (const token of id.split(/\s+/)) {
      if (token && !unique.includes(token)) {
        unique.push(token);
      }
    }
  }
  return unique.length > 0 ? unique.join(' ') : undefined;
}

export const FormFieldContext = createContext<FormFieldContextValue | null>(null);

export function useFormField(): FormFieldContextValue | null {
  return useContext(FormFieldContext);
}

export const FieldInput = forwardRef<HTMLInputElement, React.InputHTMLAttributes<HTMLInputElement>>(
  function FieldInput(
    {
      id,
      className,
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
    const isInvalid = resolvedInvalid === true || resolvedInvalid === 'true';
    const resolvedRequired =
      ariaRequired ?? (field && !field.group && field.required ? true : undefined);
    return (
      <input
        ref={ref}
        id={resolvedId}
        aria-describedby={resolvedDescribedBy}
        aria-invalid={resolvedInvalid}
        aria-required={resolvedRequired}
        className={`${className ?? inputCls}${isInvalid ? ` ${errorBorderCls}` : ''}`}
        {...rest}
      />
    );
  }
);

export const FieldSelect = forwardRef<
  HTMLSelectElement,
  React.SelectHTMLAttributes<HTMLSelectElement>
>(function FieldSelect(
  {
    id,
    className,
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
  const isInvalid = resolvedInvalid === true || resolvedInvalid === 'true';
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <select
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-invalid={resolvedInvalid}
      aria-required={resolvedRequired}
      className={`${className ?? selectCls}${isInvalid ? ` ${errorBorderCls}` : ''}`}
      {...rest}
    />
  );
});

export const FieldTextarea = forwardRef<
  HTMLTextAreaElement,
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
>(function FieldTextarea(
  {
    id,
    className,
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
  const isInvalid = resolvedInvalid === true || resolvedInvalid === 'true';
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <textarea
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-invalid={resolvedInvalid}
      aria-required={resolvedRequired}
      className={`${className ?? textareaCls}${isInvalid ? ` ${errorBorderCls}` : ''}`}
      {...rest}
    />
  );
});

export interface FilterSelectProps extends Omit<
  React.SelectHTMLAttributes<HTMLSelectElement>,
  'aria-label' | 'size'
> {
  label: string;
  size?: 'default' | 'compact';
}

export function FilterSelect({
  label,
  size = 'default',
  className,
  children,
  ...rest
}: FilterSelectProps) {
  const baseCls = size === 'compact' ? selectCompactCls : selectInlineCls;
  const resolvedClassName = className
    ? className.includes('border-control-border')
      ? className
      : `${baseCls} ${className}`
    : baseCls;

  return (
    <select aria-label={label} className={resolvedClassName} {...rest}>
      {children}
    </select>
  );
}

export interface SearchFieldProps {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder?: string;
  size?: 'default' | 'compact';
  className?: string;
  inputClassName?: string;
  clearLabel?: string;
  onClear?: () => void;
}

export function SearchField({
  value,
  onChange,
  label,
  placeholder,
  size = 'default',
  className = 'w-56',
  inputClassName,
  clearLabel = '清空搜索',
  onClear,
}: SearchFieldProps) {
  const baseInputCls = size === 'compact' ? inputCompactCls : inputCls;
  const leftPadCls = size === 'compact' ? 'pl-7' : 'pl-8';
  const defaultInputCls = `${baseInputCls} ${leftPadCls}${value ? ' pr-11 lg:pr-8' : ''}`;
  const resolvedInputCls = inputClassName
    ? `${defaultInputCls} ${inputClassName}`
    : defaultInputCls;

  return (
    <div className={`relative ${className}`}>
      <Search
        aria-hidden="true"
        className="h-3.5 w-3.5 text-ink-muted absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
      />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={label}
        className={resolvedInputCls}
      />
      {value && (
        <button
          type="button"
          aria-label={clearLabel}
          title={clearLabel}
          onClick={() => {
            if (onClear) {
              onClear();
            } else {
              onChange('');
            }
          }}
          className="absolute right-0 lg:right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-0.5 text-ink-muted hover:text-ink-primary"
        >
          <X className="h-3.5 w-3.5 lg:h-3 lg:w-3" />
        </button>
      )}
    </div>
  );
}

export function FormRow({
  label,
  required,
  tip,
  extra,
  error,
  fullWidth = false,
  group = false,
  children,
}: {
  label: string;
  required?: boolean;
  tip?: string;
  extra?: React.ReactNode;
  error?: React.ReactNode;
  fullWidth?: boolean;
  group?: boolean;
  children: React.ReactNode;
}) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const hasError = Boolean(error);
  const errorId = hasError ? `${baseId}-error` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
    errorId,
    invalid: hasError,
    required,
    group,
  };

  const errorBlock = hasError ? (
    <div
      id={errorId}
      role="alert"
      className="mt-1 flex items-center gap-1.5 text-xs text-ink-danger"
    >
      <AlertCircle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span>{error}</span>
    </div>
  ) : null;

  if (group) {
    return (
      <FormFieldContext.Provider value={ctxValue}>
        <fieldset
          aria-describedby={mergeDescribedBy(errorId, hintId)}
          className="min-w-0 border-0 p-0 m-0"
        >
          <legend id={labelId} className="sr-only">
            {label}
            {required && '（必填）'}
          </legend>
          <div className="grid grid-cols-1 sm:grid-cols-[160px_1fr] gap-1.5 sm:gap-4 items-start py-2">
            <div className="sm:pt-1.5 text-[13px] font-medium text-slate-700 dark:text-zinc-300 flex items-center">
              <span aria-hidden="true">{label}</span>
              {required && (
                <span className="text-ink-danger ml-0.5" aria-hidden="true">
                  *
                </span>
              )}
              {tip && <Tooltip text={tip} label={label} />}
            </div>
            <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
              {children}
              {errorBlock}
              {extra && (
                <div id={hintId} className="mt-1 text-xs text-ink-muted">
                  {extra}
                </div>
              )}
            </div>
          </div>
        </fieldset>
      </FormFieldContext.Provider>
    );
  }

  return (
    <FormFieldContext.Provider value={ctxValue}>
      <div className="grid grid-cols-1 sm:grid-cols-[160px_1fr] gap-1.5 sm:gap-4 items-start py-2">
        <div className="sm:pt-1.5 text-[13px] font-medium text-slate-700 dark:text-zinc-300 flex items-center">
          <label id={labelId} htmlFor={controlId} className="inline-flex items-center">
            <span>{label}</span>
            {required && (
              <span className="text-ink-danger ml-0.5" aria-hidden="true">
                *
              </span>
            )}
          </label>
          {tip && <Tooltip text={tip} label={label} />}
        </div>
        <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
          {children}
          {errorBlock}
          {extra && (
            <div id={hintId} className="mt-1 text-xs text-ink-muted">
              {extra}
            </div>
          )}
        </div>
      </div>
    </FormFieldContext.Provider>
  );
}

export interface FormFieldProps {
  label: React.ReactNode;
  required?: boolean;
  tip?: string;
  extra?: React.ReactNode;
  error?: React.ReactNode;
  className?: string;
  labelClassName?: string;
  extraClassName?: string;
  children: React.ReactNode;
}

export function FormField({
  label,
  required,
  tip,
  extra,
  error,
  className,
  labelClassName = 'block text-xs font-medium text-ink-muted mb-1',
  extraClassName = 'mt-1.5 text-[11px] text-ink-muted',
  children,
}: FormFieldProps) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const hasError = Boolean(error);
  const errorId = hasError ? `${baseId}-error` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
    errorId,
    invalid: hasError,
    required,
    group: false,
  };

  return (
    <FormFieldContext.Provider value={ctxValue}>
      <div className={className}>
        {tip ? (
          <div className="flex items-center mb-1">
            <label
              id={labelId}
              htmlFor={controlId}
              className={`${labelClassName} mb-0 inline-flex items-center`}
            >
              <span>{label}</span>
              {required && (
                <span className="text-ink-danger ml-0.5" aria-hidden="true">
                  *
                </span>
              )}
            </label>
            <Tooltip text={tip} label={typeof label === 'string' ? label : undefined} />
          </div>
        ) : (
          <label id={labelId} htmlFor={controlId} className={labelClassName}>
            {label}
            {required && (
              <span className="text-ink-danger ml-0.5" aria-hidden="true">
                *
              </span>
            )}
          </label>
        )}
        {children}
        {hasError && (
          <div
            id={errorId}
            role="alert"
            className="mt-1 flex items-center gap-1.5 text-xs text-ink-danger"
          >
            <AlertCircle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{error}</span>
          </div>
        )}
        {extra && (
          <div id={hintId} className={extraClassName}>
            {extra}
          </div>
        )}
      </div>
    </FormFieldContext.Provider>
  );
}

export interface FieldGroupProps {
  legend: React.ReactNode;
  legendClassName?: string;
  className?: string;
  extra?: React.ReactNode;
  extraClassName?: string;
  children: React.ReactNode;
}

export function FieldGroup({
  legend,
  legendClassName = 'block w-full p-0 text-xs font-medium text-ink-muted mb-2',
  className,
  extra,
  extraClassName = 'mt-1.5 text-[11px] text-ink-muted',
  children,
}: FieldGroupProps) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
    group: true,
  };

  return (
    <FormFieldContext.Provider value={ctxValue}>
      <fieldset
        aria-describedby={hintId}
        className={`min-w-0 border-0 p-0 m-0${className ? ` ${className}` : ''}`}
      >
        <legend id={labelId} className={legendClassName}>
          {legend}
        </legend>
        {children}
        {extra && (
          <div id={hintId} className={extraClassName}>
            {extra}
          </div>
        )}
      </fieldset>
    </FormFieldContext.Provider>
  );
}

export interface CheckboxProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'type'> {
  label?: React.ReactNode;
  wrapperClassName?: string;
  onWrapperClick?: React.MouseEventHandler<HTMLLabelElement>;
}

export const Checkbox = forwardRef<HTMLInputElement, CheckboxProps>(function Checkbox(
  { label, className, wrapperClassName, onWrapperClick, disabled, ...rest },
  ref
) {
  return (
    <label
      onClick={onWrapperClick}
      className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 shrink-0 select-none ${
        disabled ? 'cursor-not-allowed' : 'cursor-pointer'
      }${wrapperClassName ? ` ${wrapperClassName}` : ''}`}
    >
      <input
        ref={ref}
        type="checkbox"
        disabled={disabled}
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
  ariaLabel,
  ariaLabelledBy,
  ariaDescribedBy,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label?: string;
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

  const hasToggledRef = useRef(false);
  const handleToggle = () => {
    hasToggledRef.current = true;
    onChange(!checked);
  };

  return (
    <label className="inline-flex items-center gap-2 cursor-pointer select-none">
      <button
        type="button"
        role="switch"
        id={bindRowControl ? field!.controlId : undefined}
        aria-checked={checked}
        aria-label={ariaLabel}
        aria-labelledby={labelledBy}
        aria-describedby={describedBy}
        aria-invalid={isInvalid ? true : undefined}
        onClick={handleToggle}
        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-9 shrink-0 rounded-full"
      >
        <span
          className={`relative inline-flex h-5 w-9 shrink-0 rounded-full border-2 transition-colors duration-200 ${
            isInvalid ? 'border-red-500 dark:border-red-400' : 'border-transparent'
          } ${checked ? 'bg-surface-accent' : 'bg-control-track-off'}`}
        >
          <span
            className={`pointer-events-none inline-block h-4 w-4 transform rounded-full transition-transform duration-200 ease-[var(--ease-spring)] ${
              checked ? 'translate-x-4 bg-ink-accent' : 'translate-x-0 bg-white'
            } ${
              hasToggledRef.current
                ? checked
                  ? 'switch-thumb-jelly-on'
                  : 'switch-thumb-jelly-off'
                : ''
            }`}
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
