import { useEffect, useId, useRef, useState } from 'react';
import { Play } from 'lucide-react';
import type { RegexMappingRule } from '../../../types/common';
import { isAbortError } from '../../../api/client';
import { integrationsApi } from '../../../api/integrations';
import { getErrorMessage } from '../../../utils/error';
import { AlertBanner } from '../../ui/AlertBanner';
import { LiveStatus } from '../../ui/Status';
import { btnSecondaryCls, inputCls } from '../../ui/styles';

export interface RegexRulesTesterProps {
  rules: RegexMappingRule[];
  sharedRules: RegexMappingRule[];
}

export function RegexRulesTester({ rules, sharedRules }: RegexRulesTesterProps) {
  const errId = useId();
  const [samplePath, setSamplePath] = useState('/my-drive/动漫/S01E01.mkv');
  const [previewOut, setPreviewOut] = useState<{ output_path: string; matched: boolean } | null>(
    null
  );
  const [previewErr, setPreviewErr] = useState('');
  const [testing, setTesting] = useState(false);
  const requestSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      requestSeqRef.current += 1;
      abortRef.current?.abort();
      abortRef.current = null;
    };
  }, []);

  const runPreview = async () => {
    if (!samplePath.trim()) {
      abortRef.current?.abort();
      abortRef.current = null;
      requestSeqRef.current += 1;
      setTesting(false);
      setPreviewOut(null);
      setPreviewErr('请输入测试路径');
      return;
    }

    abortRef.current?.abort();
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    const reqId = ++requestSeqRef.current;
    setTesting(true);
    setPreviewErr('');
    try {
      const res = await integrationsApi.previewRegexRules(
        {
          sample_path: samplePath,
          shared_rules: sharedRules,
          rules,
        },
        { signal: ctrl.signal }
      );
      if (ctrl.signal.aborted || reqId !== requestSeqRef.current) return;
      setPreviewOut(res);
    } catch (e: unknown) {
      if (isAbortError(e) || ctrl.signal.aborted || reqId !== requestSeqRef.current) return;
      setPreviewOut(null);
      setPreviewErr(getErrorMessage(e));
    } finally {
      if (abortRef.current === ctrl) {
        abortRef.current = null;
      }
      if (reqId === requestSeqRef.current) {
        setTesting(false);
      }
    }
  };

  return (
    <div className="relative rounded-md border border-border-default bg-surface-subtle/70 dark:bg-surface-canvas/60 p-2.5 space-y-1.5 max-w-2xl">
      <div className="flex flex-col sm:flex-row gap-1.5">
        <input
          value={samplePath}
          onChange={(e) => {
            setSamplePath(e.target.value);
            if (previewErr === '请输入测试路径') setPreviewErr('');
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              void runPreview();
            }
          }}
          placeholder="输入测试路径..."
          aria-label="测试路径"
          aria-invalid={previewErr ? true : undefined}
          aria-describedby={previewErr ? errId : undefined}
          className={`${inputCls} ${previewErr ? 'border-border-danger focus:border-ink-danger' : ''} font-mono lg:text-xs flex-1`}
        />
        <button
          type="button"
          aria-busy={testing || undefined}
          onClick={() => void runPreview()}
          className={btnSecondaryCls}
        >
          <Play className="h-3.5 w-3.5" aria-hidden="true" /> 测试匹配
        </button>
      </div>
      {previewErr && (
        <div id={errId}>
          <AlertBanner variant="danger" compact>
            {previewErr}
          </AlertBanner>
        </div>
      )}
      <LiveStatus className={previewOut ? 'text-xs font-mono flex items-center gap-2' : 'sr-only'}>
        {previewOut && (
          <>
            <span
              className={
                previewOut.matched
                  ? 'text-emerald-700 dark:text-emerald-400'
                  : 'text-amber-700 dark:text-amber-400'
              }
            >
              [{previewOut.matched ? '命中' : '未命中'}]
            </span>
            <span className="min-w-0 truncate">{previewOut.output_path}</span>
          </>
        )}
      </LiveStatus>
    </div>
  );
}
