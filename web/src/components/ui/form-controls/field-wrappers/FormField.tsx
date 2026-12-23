import React, { useId } from 'react';
import { Tooltip } from '../../Tooltip';
import { FormFieldContext, type FormFieldContextValue } from '../../formFieldContext';
import { FieldErrorMessage } from './FieldErrorMessage';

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
        <FieldErrorMessage id={errorId} error={error} />
        {extra && (
          <div id={hintId} className={extraClassName}>
            {extra}
          </div>
        )}
      </div>
    </FormFieldContext.Provider>
  );
}
