export interface ConfigArrayModalState<T> {
  idx: number;
  item: T;
}

export type FieldValidationErrors = Record<string, string>;

export interface UseConfigArrayModalOptions<T> {
  items: T[];
  onSaveList: (nextList: T[]) => Promise<void>;
  validate?: (item: T, isEditing: boolean) => string | null | undefined;
  validateFields?: (item: T, isEditing: boolean) => Partial<Record<string, string | undefined>>;
  onSuccess?: (message: string) => void;
  onError?: (message: string) => void;
  successMessage?: string;
}
