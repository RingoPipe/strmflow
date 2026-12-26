import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

function canonicalize(value: unknown): unknown {
  if (value === null || typeof value !== 'object') {
    return value;
  }
  if (Array.isArray(value)) {
    return value.map(canonicalize);
  }
  const obj = value as Record<string, unknown>;
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(obj).sort()) {
    const v = obj[key];
    if (v !== undefined) {
      sorted[key] = canonicalize(v);
    }
  }
  return sorted;
}

export function serializeNormalized(value: unknown): string {
  return JSON.stringify(canonicalize(value));
}

interface UseConfigDraftOptions<TSource, TDraft> {
  /** Select or normalize the source value into the draft shape. Defaults to identity. */
  select?: (source: TSource) => TDraft;
  /** Optional normalizer applied before dirty comparison. */
  normalize?: (value: TDraft) => unknown;
  /** Called whenever the draft resets or syncs cleanly from source (e.g. syncing derived text). */
  onSync?: (syncedDraft: TDraft) => void;
}

interface UseConfigDraftResult<TDraft> {
  draft: TDraft;
  setDraft: React.Dispatch<React.SetStateAction<TDraft>>;
  isDirty: boolean;
  reset: () => void;
  /**
   * Wraps an async save call so that when the save succeeds, the draft is resynced
   * to the updated source (even if the server returns an identical masked payload),
   * while a failed save preserves the user's local edits.
   */
  runSave: <T>(saveFn: () => Promise<T>) => Promise<T>;
}

/**
 * Manages a cloned draft slice of configuration with normalized dirty detection,
 * clean prop syncing on external updates, post-save resyncing, and one-click reset.
 */
export function useConfigDraft<TSource, TDraft>(
  source: TSource,
  options: UseConfigDraftOptions<TSource, TDraft> & {
    select: (source: TSource) => TDraft;
  }
): UseConfigDraftResult<TDraft>;
export function useConfigDraft<TSource>(
  source: TSource,
  options?: Omit<UseConfigDraftOptions<TSource, TSource>, 'select'>
): UseConfigDraftResult<TSource>;
export function useConfigDraft<TSource, TDraft = TSource>(
  source: TSource,
  options?: UseConfigDraftOptions<TSource, TDraft>
): UseConfigDraftResult<TDraft> {
  const selectRef = useRef(options?.select);
  selectRef.current = options?.select;

  const normalizeRef = useRef(options?.normalize);
  normalizeRef.current = options?.normalize;

  const onSyncRef = useRef(options?.onSync);
  onSyncRef.current = options?.onSync;

  const selectSource = useCallback((src: TSource): TDraft => {
    const selected = selectRef.current ? selectRef.current(src) : (src as unknown as TDraft);
    return structuredClone(selected);
  }, []);

  const toComparable = useCallback((val: TDraft): string => {
    const normalized = normalizeRef.current ? normalizeRef.current(val) : val;
    return serializeNormalized(normalized);
  }, []);

  const normalizedSource = useMemo(() => selectSource(source), [source, selectSource]);

  const sourceKey = useMemo(() => toComparable(normalizedSource), [normalizedSource, toComparable]);

  const [draft, setDraft] = useState<TDraft>(() => structuredClone(normalizedSource));

  const draftKey = useMemo(() => toComparable(draft), [draft, toComparable]);
  const isDirty = draftKey !== sourceKey;

  const latestSourceRef = useRef<TDraft>(normalizedSource);
  latestSourceRef.current = normalizedSource;

  const prevSourceKeyRef = useRef<string>(sourceKey);
  const draftKeyRef = useRef<string>(draftKey);
  draftKeyRef.current = draftKey;

  const mountedRef = useRef<boolean>(true);
  const activeSavesRef = useRef<number>(0);
  const saveSeqRef = useRef<number>(0);
  const syncEpochRef = useRef<number>(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // Sync incoming source updates when clean or when a save is in progress
  useEffect(() => {
    if (sourceKey === prevSourceKeyRef.current) {
      return;
    }
    const wasDirty = draftKeyRef.current !== prevSourceKeyRef.current;
    prevSourceKeyRef.current = sourceKey;

    if (!wasDirty || activeSavesRef.current > 0) {
      if (activeSavesRef.current > 0) {
        syncEpochRef.current += 1;
      }
      const nextDraft = structuredClone(latestSourceRef.current);
      setDraft(nextDraft);
      onSyncRef.current?.(nextDraft);
    }
  }, [sourceKey]);

  const reset = useCallback(() => {
    if (!mountedRef.current) {
      return;
    }
    const fresh = structuredClone(latestSourceRef.current);
    setDraft(fresh);
    onSyncRef.current?.(fresh);
  }, []);

  const runSave = useCallback(async <T>(saveFn: () => Promise<T>): Promise<T> => {
    const saveSeq = ++saveSeqRef.current;
    const startSyncEpoch = syncEpochRef.current;
    activeSavesRef.current += 1;
    try {
      const result = await saveFn();
      // If source didn't change during saveFn (e.g. server masked secrets back to empty string
      // or parent setConfig is batched to the next render), reset draft to latest source now so
      // isDirty clears immediately and any batched source update will sync cleanly.
      if (
        mountedRef.current &&
        saveSeq === saveSeqRef.current &&
        syncEpochRef.current === startSyncEpoch
      ) {
        const fresh = structuredClone(latestSourceRef.current);
        setDraft(fresh);
        onSyncRef.current?.(fresh);
      }
      return result;
    } finally {
      activeSavesRef.current = Math.max(0, activeSavesRef.current - 1);
    }
  }, []);

  return {
    draft,
    setDraft,
    isDirty,
    reset,
    runSave,
  };
}
