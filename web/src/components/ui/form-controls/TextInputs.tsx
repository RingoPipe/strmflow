import React, { forwardRef, useRef } from 'react';
import { Search, X } from 'lucide-react';
import { inputCls, inputCompactCls, textareaCls } from '../styles';
import { useFormField } from '../formFieldContext';
import { errorBorderCls, mergeDescribedBy } from './shared';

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
  const inputRef = useRef<HTMLInputElement | null>(null);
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
        ref={inputRef}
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
            inputRef.current?.focus();
          }}
          className="absolute right-0 lg:right-1.5 top-1/2 -translate-y-1/2 inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded lg:p-0.5 text-ink-muted hover:text-ink-primary"
        >
          <X className="h-3.5 w-3.5 lg:h-3 lg:w-3" aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
