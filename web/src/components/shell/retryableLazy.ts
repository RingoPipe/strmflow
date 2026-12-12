import { lazy, type ComponentType, type LazyExoticComponent } from 'react';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export interface RetryableLazyComponent<T extends ComponentType<any>> {
  getComponent: () => LazyExoticComponent<T>;
  reset: () => void;
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function createRetryableLazy<T extends ComponentType<any>>(
  loader: () => Promise<{ default: T }>
): RetryableLazyComponent<T> {
  let Component = lazy(loader);
  return {
    getComponent: () => Component,
    reset: () => {
      Component = lazy(loader);
    },
  };
}
