import React, { useId } from 'react';
import { FormFieldContext, type FormFieldContextValue } from '../../formFieldContext';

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
