import { useState } from 'react';
import { FlaskConical, Loader2 } from 'lucide-react';
import type { MoviePilotConfig, MpTemplateParseResult } from '../../types/config';
import { FieldInput, FieldTextarea, FormRow } from '../ui/FormControls';
import { MetaTag } from '../ui/PrecisionPrimitives';
import { Panel } from '../ui/Layout';
import { SegmentedControl } from '../ui/SegmentedControl';
import { btnSecondaryCls, inputCls } from '../ui/styles';
import {
  CLASSIC_MOVIE_PRESET,
  CLASSIC_TV_PRESET,
  DEFAULT_SAMPLE_PATH,
  DOT_MOVIE_PRESET,
  DOT_TV_PRESET,
  MATCHED_BY_LABEL,
  SAMPLE_KIND_OPTIONS,
  type MoviePilotSampleKind,
} from './moviePilotHelpers';

interface MoviePilotTemplatePanelProps {
  mpCfg: MoviePilotConfig;
  testingParse: boolean;
  parseResult: MpTemplateParseResult | null;
  onChangeMpCfg: (next: MoviePilotConfig) => void;
  onTestParse: (sample: string, mediaKind: string) => void;
}

export function MoviePilotTemplatePanel({
  mpCfg,
  testingParse,
  parseResult,
  onChangeMpCfg,
  onTestParse,
}: MoviePilotTemplatePanelProps) {
  const [samplePath, setSamplePath] = useState(DEFAULT_SAMPLE_PATH);
  const [sampleKind, setSampleKind] = useState<MoviePilotSampleKind>('episode');

  return (
    <Panel
      title="命名模板反向解析（本地零网络）"
      right={
        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={() =>
              onChangeMpCfg({
                ...mpCfg,
                movie_rename_format: DOT_MOVIE_PRESET,
                tv_rename_format: DOT_TV_PRESET,
              })
            }
            className={btnSecondaryCls}
          >
            点号风格示例
          </button>
          <button
            type="button"
            onClick={() =>
              onChangeMpCfg({
                ...mpCfg,
                movie_rename_format: CLASSIC_MOVIE_PRESET,
                tv_rename_format: CLASSIC_TV_PRESET,
              })
            }
            className={btnSecondaryCls}
          >
            MP 默认示例
          </button>
        </div>
      }
    >
      <div className="max-w-3xl space-y-2">
        <p className="text-xs text-ink-muted leading-relaxed">
          填入 MoviePilot / NEO
          的电影与剧集输出命名模板后，入库通知会按槽位在本地微秒级反解分辨率、片源、编码、语言与制作组，不依赖外部网络。留空时自动走增强通用正则。
        </p>

        <FormRow
          label="电影重命名模板"
          tip="对应 MOVIE_RENAME_FORMAT，支持 Jinja2 变量与 {% if %} 可选段"
        >
          <FieldTextarea
            rows={2}
            value={mpCfg.movie_rename_format}
            onChange={(e) => onChangeMpCfg({ ...mpCfg, movie_rename_format: e.target.value })}
            placeholder={DOT_MOVIE_PRESET}
            className={`${inputCls} h-auto py-2 font-mono text-xs leading-relaxed`}
          />
        </FormRow>

        <FormRow
          label="剧集 / 动漫模板"
          tip="对应 TV_RENAME_FORMAT，支持 {{season_episode}}、{{releaseGroup}} 等变量"
        >
          <FieldTextarea
            rows={2}
            value={mpCfg.tv_rename_format}
            onChange={(e) => onChangeMpCfg({ ...mpCfg, tv_rename_format: e.target.value })}
            placeholder={DOT_TV_PRESET}
            className={`${inputCls} h-auto py-2 font-mono text-xs leading-relaxed`}
          />
        </FormRow>

        <div className="pt-2 border-t border-border-subtle space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs font-medium text-ink-secondary">实时文件名解析测试</span>
            <SegmentedControl
              value={sampleKind}
              onChange={setSampleKind}
              ariaLabel="测试媒体类型"
              options={SAMPLE_KIND_OPTIONS}
            />
          </div>

          <div className="flex flex-col sm:flex-row gap-2">
            <FieldInput
              value={samplePath}
              onChange={(e) => setSamplePath(e.target.value)}
              placeholder="输入任意 .strm / .mkv 文件名测试拆解效果"
              aria-label="测试文件名"
              className={`${inputCls} font-mono text-xs flex-1`}
            />
            <button
              type="button"
              disabled={testingParse || !samplePath.trim()}
              aria-busy={testingParse || undefined}
              onClick={() => onTestParse(samplePath, sampleKind)}
              className={`${btnSecondaryCls} shrink-0`}
            >
              {testingParse ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              测试解析
            </button>
          </div>

          <div role="status" aria-live="polite" aria-atomic="true">
            {parseResult && (
              <div className="rounded-lg border border-border-subtle bg-surface-subtle/60 p-3 space-y-2">
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="inline-flex items-center gap-1.5 font-medium text-ink-success">
                    <span
                      className="h-1.5 w-1.5 rounded-full bg-indicator-good"
                      aria-hidden="true"
                    />
                    {MATCHED_BY_LABEL[parseResult.matched_by] ?? parseResult.matched_by}
                  </span>
                  {parseResult.season_episode && (
                    <MetaTag>{`季集: ${parseResult.season_episode}`}</MetaTag>
                  )}
                  {parseResult.year && <MetaTag>{`年份: ${parseResult.year}`}</MetaTag>}
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <MetaTag>{`质量: ${parseResult.quality || '未命中'}`}</MetaTag>
                  <MetaTag>{`规格: ${parseResult.media_specs || '无'}`}</MetaTag>
                  <MetaTag>{`制作组: ${parseResult.specs?.release_group || '未命中'}`}</MetaTag>
                  <MetaTag>{`语言: ${parseResult.specs?.language || '未命中'}`}</MetaTag>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </Panel>
  );
}
