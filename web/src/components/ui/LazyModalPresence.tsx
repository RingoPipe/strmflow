import { Fragment, useRef, useState } from 'react';
import type React from 'react';
import { MODAL_EXIT_DURATION_MS, useAnimatedPresence } from '../../hooks/useAnimatedPresence';

export interface BooleanLazyModalPresenceProps {
  open: boolean;
  exitDurationMs?: number;
  children: React.ReactNode | ((open: boolean) => React.ReactNode);
}

export interface DataLazyModalPresenceProps<T> {
  data: T | null | undefined;
  open?: boolean;
  exitDurationMs?: number;
  children: (data: T, open: boolean) => React.ReactNode;
}

export function LazyModalPresence<T>(props: DataLazyModalPresenceProps<T>): React.ReactNode;
export function LazyModalPresence(props: BooleanLazyModalPresenceProps): React.ReactNode;
export function LazyModalPresence<T>(
  props: DataLazyModalPresenceProps<T> | BooleanLazyModalPresenceProps
): React.ReactNode {
  const hasDataProp = 'data' in props;
  const rawData = hasDataProp ? props.data : undefined;
  const isOpen = hasDataProp
    ? (props.open ?? true) && rawData !== null && rawData !== undefined
    : props.open;

  const [prevOpen, setPrevOpen] = useState(isOpen);
  const [sessionKey, setSessionKey] = useState(isOpen ? 1 : 0);
  if (isOpen !== prevOpen) {
    setPrevOpen(isOpen);
    if (isOpen) {
      setSessionKey((prev) => prev + 1);
    }
  }

  const { mounted } = useAnimatedPresence(isOpen, {
    exitDurationMs: props.exitDurationMs ?? MODAL_EXIT_DURATION_MS,
  });

  const lastDataRef = useRef<T | null>(null);
  if (hasDataProp) {
    if (isOpen && rawData !== null && rawData !== undefined) {
      lastDataRef.current = rawData;
    } else if (!mounted) {
      lastDataRef.current = null;
    }
  }

  if (!mounted) {
    return null;
  }

  if (hasDataProp) {
    const activeData =
      isOpen && rawData !== null && rawData !== undefined ? rawData : lastDataRef.current;
    if (activeData === null || activeData === undefined) {
      return null;
    }
    return <Fragment key={sessionKey}>{props.children(activeData, isOpen)}</Fragment>;
  }

  return (
    <Fragment key={sessionKey}>
      {typeof props.children === 'function' ? props.children(isOpen) : props.children}
    </Fragment>
  );
}
