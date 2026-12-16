import { useEffect, useState } from 'react';
import { Download, FlaskConical, Loader2, PlugZap } from 'lucide-react';
import type { MoviePilotConfig, MpTemplateParseResult } from '../../types';
import {
  FieldInput,
  FieldTextarea,
  FormRow,
  MetaTag,
  Panel,
  SegmentedControl,
  Switch,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';

const DOT_MOVIE_PRESET =
  '{{title}} ({{year}})/{{title}} ({{year}}) {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}';

const DOT_TV_PRESET =
  '{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}';

const CLASSIC_MOVIE_PRESET =
  '{{title}}{% if year %} ({{year}}){% endif %}/{{title}}{% if year %} ({{year}}){% endif %}{% if part %}-{{part}}{% endif %}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}';

const CLASSIC_TV_PRESET =
  '{{title}}{% if year %} ({{year}}){% endif %}/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}';

interface MoviePilotTabProps {
  mpCfg: MoviePilotConfig;
  testingMp: boolean;
  syncingMp: boolean;
  testingParse: boolean;
  parseResult: MpTemplateParseResult | null;
  onChangeMpCfg: (next: MoviePilotConfig) => void;
  onTestConnection: () => void;
  onSyncTemplates: () => void;
  onTestParse: (sample: string, mediaKind: string) => void;
}

const MATCHED_BY_LABEL: Record<string, string> = {
  movie_template: '电影模板反解',
  tv_template: '剧集模板反解',
  regex_fallback: '通用正则兜底',
};

const SAMPLE_KIND_OPTIONS = [
  { value: 'episode', label: '剧集' },
  { value: 'movie', label: '电影' },
] as const;

export function MoviePilotTab({
  mpCfg,
  testingMp,
  syncingMp,
  testingParse,
  parseResult,
  onChangeMpCfg,
  onTestConnection,
  onSyncTemplates,
  onTestParse,
}: MoviePilotTabProps) {
  const [samplePath, setSamplePath] = useState(
    '药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm'
  );
  const [sampleKind, setSampleKind] = useState<'episode' | 'movie'>('episode');
  const [timeoutText, setTimeoutText] = useState(() => String(mpCfg.timeout_seconds));

  useEffect(() => {
    setTimeoutText(String(mpCfg.timeout_seconds));
  }, [mpCfg.timeout_seconds]);

  return (
    <div className="space-y-5">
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
                        className="h-1.5 w-1.5 rounded-full bg-emerald-500"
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
                    <MetaTag>{`制作组: ${parseResult.specs.release_group || '未命中'}`}</MetaTag>
                    <MetaTag>{`语言: ${parseResult.specs.language || '未命中'}`}</MetaTag>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </Panel>

      <Panel title="连接 MoviePilot / NEO（可选弱依赖）">
        <div className="max-w-2xl space-y-1">
          <FormRow label="启用 MP 联动" tip="完全可选，关闭或离线时不影响本地模板反解与通知推送">
            <div className="pt-1">
              <Switch
                checked={mpCfg.enabled}
                onChange={(v) => onChangeMpCfg({ ...mpCfg, enabled: v })}
              />
            </div>
          </FormRow>

          <FormRow label="服务地址" tip="支持 MoviePilot v2 与 NEO，填写内网或反代地址">
            <FieldInput
              value={mpCfg.host}
              onChange={(e) => onChangeMpCfg({ ...mpCfg, host: e.target.value })}
              placeholder="http://127.0.0.1:3000"
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>

          <FormRow
            label="API Key"
            tip="对应 MoviePilot 的 API_TOKEN（使用 X-API-KEY 请求头鉴权）"
            extra={
              mpCfg.clear_api_key
                ? '已标记为保存时清空已存密钥，重新输入新密钥可取消。'
                : '已保存的密钥不会回显，留空保存将保留原密钥。'
            }
          >
            <div className="flex flex-wrap gap-2">
              <FieldInput
                type="password"
                value={mpCfg.api_key}
                onChange={(e) =>
                  onChangeMpCfg({
                    ...mpCfg,
                    api_key: e.target.value,
                    clear_api_key: false,
                  })
                }
                placeholder="输入 API_TOKEN（留空保留已存密钥）"
                className={`${inputCls} font-mono text-xs flex-1 min-w-0 sm:min-w-[200px]`}
              />
              <button
                type="button"
                aria-pressed={Boolean(mpCfg.clear_api_key)}
                onClick={() =>
                  onChangeMpCfg({
                    ...mpCfg,
                    api_key: '',
                    clear_api_key: !mpCfg.clear_api_key,
                  })
                }
                className={
                  mpCfg.clear_api_key
                    ? 'inline-flex items-center justify-center gap-1.5 min-h-[34px] rounded-lg border border-border-danger bg-surface-danger px-3 py-1.5 text-xs font-medium text-ink-danger hover:bg-surface-danger-hover transition-colors shrink-0'
                    : btnSecondaryCls
                }
              >
                {mpCfg.clear_api_key ? '保存时清空' : '清空密钥'}
              </button>
              <button
                type="button"
                disabled={testingMp || !mpCfg.host.trim()}
                onClick={onTestConnection}
                className={btnSecondaryCls}
              >
                {testingMp ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <PlugZap className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                测试连接
              </button>
              <button
                type="button"
                disabled={syncingMp || !mpCfg.host.trim()}
                onClick={onSyncTemplates}
                className={btnSecondaryCls}
              >
                {syncingMp ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <Download className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                一键同步模板
              </button>
            </div>
          </FormRow>

          <FormRow
            label="入库识别兜底"
            tip="仅当 Emby 与本地模板仍缺评分/制作组/横版图时短超时查询 MP"
            extra="超时或 MP 不可达会自动静默降级，绝不阻塞 Emby 入库通知。"
          >
            <div className="pt-1">
              <Switch
                checked={mpCfg.enable_recognize_fallback}
                onChange={(v) => onChangeMpCfg({ ...mpCfg, enable_recognize_fallback: v })}
              />
            </div>
          </FormRow>

          {mpCfg.enable_recognize_fallback && (
            <FormRow label="兜底超时 (秒)" tip="建议保持 2–5 秒，支持 1–15 秒，避免拖慢入库通知">
              <FieldInput
                type="text"
                inputMode="numeric"
                value={timeoutText}
                onChange={(e) => {
                  const raw = e.target.value;
                  setTimeoutText(raw);
                  const trimmed = raw.trim();
                  if (!trimmed || !/^\d+$/.test(trimmed)) return;
                  const n = Number.parseInt(trimmed, 10);
                  if (Number.isFinite(n) && n >= 1 && n <= 15) {
                    onChangeMpCfg({
                      ...mpCfg,
                      timeout_seconds: n,
                    });
                  }
                }}
                onBlur={() => {
                  const trimmed = timeoutText.trim();
                  if (!trimmed || !/^\d+$/.test(trimmed)) {
                    setTimeoutText(String(mpCfg.timeout_seconds));
                    return;
                  }
                  const n = Number.parseInt(trimmed, 10);
                  const clamped = Number.isFinite(n) ? Math.min(15, Math.max(1, n)) : 3;
                  setTimeoutText(String(clamped));
                  if (clamped !== mpCfg.timeout_seconds) {
                    onChangeMpCfg({
                      ...mpCfg,
                      timeout_seconds: clamped,
                    });
                  }
                }}
                className={`${inputCls} w-28 font-mono tabular-nums`}
              />
            </FormRow>
          )}
        </div>
      </Panel>
    </div>
  );
}
