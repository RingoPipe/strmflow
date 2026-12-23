import React from 'react';
import { AlertCircle } from 'lucide-react';

export interface FieldErrorMessageProps {
  id?: string;
  error?: React.ReactNode;
}

export function FieldErrorMessage({ id, error }: FieldErrorMessageProps) {
  if (!error) {
    return null;
  }

  return (
    <div id={id} role="alert" className="mt-1 flex items-center gap-1.5 text-xs text-ink-danger">
      <AlertCircle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span>{error}</span>
    </div>
  );
}
