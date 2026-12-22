import React, { forwardRef } from 'react';
import { selectCls, selectCompactCls, selectInlineCls } from '../styles';
import { useFormField } from '../formFieldContext';
import { errorBorderCls, mergeDescribedBy } from './shared';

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
