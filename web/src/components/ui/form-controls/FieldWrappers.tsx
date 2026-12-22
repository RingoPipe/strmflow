import React, { useId } from 'react';
import { AlertCircle } from 'lucide-react';
import { Tooltip } from '../Tooltip';
import { FormFieldContext, type FormFieldContextValue } from '../formFieldContext';
import { mergeDescribedBy } from './shared';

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
