import React, { useId } from 'react';
import { Tooltip } from '../../Tooltip';
import { FormFieldContext, type FormFieldContextValue } from '../../formFieldContext';
import { mergeDescribedBy } from '../shared';
import { FieldErrorMessage } from './FieldErrorMessage';

export interface FormRowProps {
  label: string;
  required?: boolean;
  tip?: string;
  extra?: React.ReactNode;
  error?: React.ReactNode;
  fullWidth?: boolean;
  group?: boolean;
  children: React.ReactNode;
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
}: FormRowProps) {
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
              <FieldErrorMessage id={errorId} error={error} />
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
          <FieldErrorMessage id={errorId} error={error} />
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
