/// <reference types="vite/client" />
import React, { createContext, forwardRef, useContext, useEffect, useId } from 'react';
import { Search, X } from 'lucide-react';
import { inputCls, selectCls, selectInlineCls, textareaCls } from './styles';
import { Tooltip } from './Tooltip';

export interface FormFieldContextValue {
  controlId: string;
  labelId: string;
  hintId?: string;
  required?: boolean;
  group?: boolean;
}

export const FormFieldContext = createContext<FormFieldContextValue | null>(null);

export function useFormField(): FormFieldContextValue | null {
  return useContext(FormFieldContext);
}

export const FieldInput = forwardRef<HTMLInputElement, React.InputHTMLAttributes<HTMLInputElement>>(
  function FieldInput(
    { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
    ref
  ) {
    const field = useFormField();
    const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
    const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
    const resolvedRequired =
      ariaRequired ?? (field && !field.group && field.required ? true : undefined);
    return (
      <input
        ref={ref}
        id={resolvedId}
        aria-describedby={resolvedDescribedBy}
        aria-required={resolvedRequired}
        className={className ?? inputCls}
        {...rest}
      />
    );
  }
);

export const FieldSelect = forwardRef<
  HTMLSelectElement,
  React.SelectHTMLAttributes<HTMLSelectElement>
>(function FieldSelect(
  { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
  ref
) {
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <select
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-required={resolvedRequired}
      className={className ?? selectCls}
      {...rest}
    />
  );
});

export const FieldTextarea = forwardRef<
  HTMLTextAreaElement,
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
>(function FieldTextarea(
  { id, className, 'aria-describedby': ariaDescribedBy, 'aria-required': ariaRequired, ...rest },
  ref
) {
  const field = useFormField();
  const resolvedId = id ?? (field && !field.group ? field.controlId : undefined);
  const resolvedDescribedBy = ariaDescribedBy ?? field?.hintId;
  const resolvedRequired =
    ariaRequired ?? (field && !field.group && field.required ? true : undefined);
  return (
    <textarea
      ref={ref}
      id={resolvedId}
      aria-describedby={resolvedDescribedBy}
      aria-required={resolvedRequired}
      className={className ?? textareaCls}
      {...rest}
    />
  );
});

export interface FilterSelectProps extends Omit<
  React.SelectHTMLAttributes<HTMLSelectElement>,
  'aria-label'
> {
  label: string;
}

export function FilterSelect({
  label,
  className = selectInlineCls,
  children,
  ...rest
}: FilterSelectProps) {
  return (
    <select aria-label={label} className={className} {...rest}>
      {children}
    </select>
  );
}

export interface SearchFieldProps {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder?: string;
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
  className = 'w-56',
  inputClassName,
  clearLabel = '清空搜索',
  onClear,
}: SearchFieldProps) {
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
        className={inputClassName ?? `${inputCls} pl-8 ${value ? 'pr-11 lg:pr-8' : ''}`}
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
          className="absolute right-0 lg:right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-0.5 text-ink-muted hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50"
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
  fullWidth = false,
  group = false,
  children,
}: {
  label: string;
  required?: boolean;
  tip?: string;
  extra?: React.ReactNode;
  fullWidth?: boolean;
  group?: boolean;
  children: React.ReactNode;
}) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
    required,
    group,
  };

  if (group) {
    return (
      <FormFieldContext.Provider value={ctxValue}>
        <fieldset aria-describedby={hintId} className="min-w-0 border-0 p-0 m-0">
          <legend id={labelId} className="sr-only">
            {label}
          </legend>
          <div className="grid grid-cols-1 sm:grid-cols-[160px_1fr] gap-1.5 sm:gap-4 items-start py-2">
            <div className="sm:pt-1.5 text-[13px] font-medium text-slate-700 dark:text-zinc-300 flex items-center">
              <span aria-hidden="true">{label}</span>
              {required && (
                <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
                  *
                </span>
              )}
              {tip && <Tooltip text={tip} label={label} />}
            </div>
            <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
              {children}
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
              <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
                *
              </span>
            )}
          </label>
          {tip && <Tooltip text={tip} label={label} />}
        </div>
        <div className={fullWidth ? 'min-w-0 w-full' : 'min-w-0 max-w-xl w-full'}>
          {children}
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
  className,
  labelClassName = 'block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1',
  extraClassName = 'mt-1.5 text-[11px] text-ink-muted',
  children,
}: FormFieldProps) {
  const baseId = useId();
  const controlId = `${baseId}-control`;
  const labelId = `${baseId}-label`;
  const hintId = extra ? `${baseId}-hint` : undefined;
  const ctxValue: FormFieldContextValue = {
    controlId,
    labelId,
    hintId,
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
                <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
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
              <span className="text-red-600 dark:text-red-400 ml-0.5" aria-hidden="true">
                *
              </span>
            )}
          </label>
        )}
        {children}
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
  legendClassName = 'block w-full p-0 text-xs font-medium text-slate-600 dark:text-zinc-400 mb-2',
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
  const describedBy = ariaDescribedBy ?? (bindRowControl ? field!.hintId : undefined);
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
        onClick={() => onChange(!checked)}
        className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-9 shrink-0 rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/50 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900"
      >
        <span
          className={`relative inline-flex h-5 w-9 shrink-0 rounded-full border-2 border-transparent transition-colors duration-200 ${
            checked ? 'bg-blue-600' : 'bg-slate-300 dark:bg-zinc-700'
          }`}
        >
          <span
            className={`pointer-events-none inline-block h-4 w-4 transform rounded-full bg-white shadow-sm transition-transform duration-200 ${
              checked ? 'translate-x-4' : 'translate-x-0'
            }`}
          />
        </span>
      </button>
      {label && (
        <span id={localLabelId} className="text-[13px] text-slate-700 dark:text-zinc-300">
          {label}
        </span>
      )}
    </label>
  );
}
