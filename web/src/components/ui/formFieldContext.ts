import { createContext, useContext } from 'react';

export interface FormFieldContextValue {
  controlId: string;
  labelId: string;
  hintId?: string;
  errorId?: string;
  invalid?: boolean;
  required?: boolean;
  group?: boolean;
}

export const FormFieldContext = createContext<FormFieldContextValue | null>(null);

export function useFormField(): FormFieldContextValue | null {
  return useContext(FormFieldContext);
}
