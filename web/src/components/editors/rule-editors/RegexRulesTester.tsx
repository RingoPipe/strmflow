import { useEffect, useRef, useState } from 'react';
import { Play } from 'lucide-react';
import type { RegexMappingRule } from '../../../types/common';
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
  const [samplePath, setSamplePath] = useState('/my-drive/动漫/S01E01.mkv');
  const [previewOut, setPreviewOut] = useState<{ output_path: string; matched: boolean } | null>(
    null
  );
  const [previewErr, setPreviewErr] = useState('');
  const [testing, setTesting] = useState(false);
  const requestSeqRef = useRef(0);

  useEffect(() => {
    return () => {
      requestSeqRef.current += 1;
    };
  }, []);

  const runPreview = async () => {
    const reqId = ++requestSeqRef.current;
    setTesting(true);
    setPreviewErr('');
    try {
      const res = await integrationsApi.previewRegexRules({
        sample_path: samplePath,
        shared_rules: sharedRules,
        rules,
      });
      if (reqId !== requestSeqRef.current) return;
      setPreviewOut(res);
    } catch (e: unknown) {
      if (reqId !== requestSeqRef.current) return;
      setPreviewOut(null);
      setPreviewErr(getErrorMessage(e));
    } finally {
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
          onChange={(e) => setSamplePath(e.target.value)}
          placeholder="输入测试路径..."
          aria-label="测试路径"
          className={`${inputCls} font-mono lg:text-xs flex-1`}
        />
        <button
          type="button"
          aria-busy={testing || undefined}
          onClick={runPreview}
          className={btnSecondaryCls}
        >
          <Play className="h-3.5 w-3.5" aria-hidden="true" /> 测试匹配
        </button>
      </div>
      {previewErr && (
        <AlertBanner variant="danger" compact>
          {previewErr}
        </AlertBanner>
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
