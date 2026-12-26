import { useEffect, useRef, useState, type ReactNode } from 'react';

export interface LiveStatusProps {
  message?: string;
  children?: ReactNode;
  role?: 'status' | 'log';
  atomic?: boolean;
  debounceMs?: number;
  ready?: boolean;
  visuallyHidden?: boolean;
  className?: string;
}

export function LiveStatus({
  message,
  children,
  role = 'status',
  atomic,
  debounceMs = 0,
  ready = true,
  visuallyHidden = false,
  className = '',
}: LiveStatusProps) {
  const [liveReady, setLiveReady] = useState(false);
  const [announcedMessage, setAnnouncedMessage] = useState('');
  const hasBaselineRef = useRef(false);
  const lastMessageRef = useRef('');

  useEffect(() => {
    setLiveReady(true);
  }, []);

  useEffect(() => {
    if (message === undefined || !ready) return;

    if (!hasBaselineRef.current) {
      hasBaselineRef.current = true;
      lastMessageRef.current = message;
      return;
    }

    if (message === lastMessageRef.current) return;

    if (!Number.isFinite(debounceMs) || debounceMs <= 0) {
      lastMessageRef.current = message;
      setAnnouncedMessage(message);
      return;
    }

    const timer = window.setTimeout(() => {
      lastMessageRef.current = message;
      setAnnouncedMessage(message);
    }, debounceMs);

    return () => window.clearTimeout(timer);
  }, [message, ready, debounceMs]);

  const resolvedAtomic = atomic ?? role !== 'log';
  const resolvedClassName = [visuallyHidden ? 'sr-only' : '', className].filter(Boolean).join(' ');

  return (
    <div
      role={role}
      aria-live={liveReady ? 'polite' : 'off'}
      aria-atomic={resolvedAtomic ? 'true' : 'false'}
      className={resolvedClassName || undefined}
    >
      {message !== undefined ? announcedMessage : children}
    </div>
  );
}
