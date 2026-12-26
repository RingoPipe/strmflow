import { lazy, type LazyExoticComponent } from 'react';

type LazyComponentConstraint = Parameters<typeof lazy>[0] extends () => Promise<{
  default: infer C;
}>
  ? C
  : never;

export interface RetryableLazyComponent<T extends LazyComponentConstraint> {
  getComponent: () => LazyExoticComponent<T>;
  reset: () => void;
}

export function createRetryableLazy<T extends LazyComponentConstraint>(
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
