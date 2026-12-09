import React, { useEffect, useState } from 'react';
import {
  autoCloudWriteStreams,
  autoMetaDownloadStreams,
  formatPerAccountLoad,
  hardCloudWriteStreamCap,
  hardMetaDownloadStreamCap,
  hardTreeStreamCap,
  recommendedCloudWriteStreamCap,
  recommendedMetaDownloadStreamCap,
  recommendedTreeStreamCap,
  type CarrierSummary,
} from '../utils/streamCalibration';
import { FormRow, inputCls } from './UiPrimitives';

interface BaseStreamPolicyProps {
  label: string;
  tip?: string;
}

export interface TreePullStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'tree_pull';
  carrier: CarrierSummary;
  concurrencyMode: 'auto' | 'manual';
  concurrency: number;
  streamCap: number;
  calibratedAt?: string | null;
  totalNodesLabel?: string;
  busy?: boolean;
  onModeChange: (nextMode: 'auto' | 'manual', recommendedManual: number) => void;
  onConcurrencyChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
  onResetLock: () => void;
  onContinueCalibrate: () => void;
  onRecalibrate: () => void;
}

export interface MetaDownloadStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'meta_stream';
  direction: 'download';
  carrier: CarrierSummary;
  isLocalMount: boolean;
  streams: number;
  streamCap: number;
  onStreamsChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
}

export interface MetaUploadStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'meta_stream';
  direction: 'upload';
  writableCount: number;
  streams: number;
  streamCap: number;
  onStreamsChange: (next: number) => void;
  onStreamCapChange: (next: number) => void;
}

export interface DedupeWriteStreamPolicyProps extends BaseStreamPolicyProps {
  mode: 'dedupe_write';
  writableCount: number;
  concurrency: number;
  allowOverCap: boolean;
  writeSourceDesc: string;
  writeBlocked: boolean;
  poolSelector?: React.ReactNode;
  onConcurrencyChange: (next: number) => void;
  onAllowOverCapChange: (next: boolean) => void;
}

export type StreamPolicyFieldProps =
  | TreePullStreamPolicyProps
  | MetaDownloadStreamPolicyProps
  | MetaUploadStreamPolicyProps
  | DedupeWriteStreamPolicyProps;

const segmentWrapCls =
  'inline-flex items-center rounded-md border border-slate-200 dark:border-zinc-700 bg-slate-50 dark:bg-zinc-900 p-0.5';

const segmentBtnCls = (active: boolean) =>
  `px-2.5 py-1 rounded text-xs font-medium transition-colors ${
    active
      ? 'bg-blue-50 dark:bg-blue-950/70 text-blue-600 dark:text-blue-400'
      : 'text-slate-600 dark:text-zinc-400 hover:text-slate-900 dark:hover:text-zinc-200'
  }`;

const inlineActionBtnCls =
  'h-7 px-2.5 rounded-md border border-slate-300 dark:border-zinc-700 bg-white dark:bg-zinc-900 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-50 text-xs font-medium text-slate-700 dark:text-zinc-200 transition-colors shrink-0';

function formatCarrierCaption(carrier: CarrierSummary): string {
  return carrier.isPool
    ? `${carrier.poolName}（${carrier.accountCount} 号 · ${carrier.projectCount} 项目）`
    : '单账号（1 号 · 1 项目）';
}

export function StreamPolicyField(props: StreamPolicyFieldProps) {
  const hasActiveCapOverride =
    props.mode === 'dedupe_write' ? props.allowOverCap : props.streamCap > 0;

  const [capOpen, setCapOpen] = useState(hasActiveCapOverride);

  useEffect(() => {
    if (hasActiveCapOverride) {
      setCapOpen(true);
    }
  }, [hasActiveCapOverride]);

  if (props.mode === 'tree_pull') {
    const {
      label,
      tip,
      carrier,
      concurrencyMode,
      concurrency,
      streamCap,
      calibratedAt,
      totalNodesLabel,
      busy,
      onModeChange,
      onConcurrencyChange,
      onStreamCapChange,
      onResetLock,
      onContinueCalibrate,
      onRecalibrate,
    } = props;

    const recCap = recommendedTreeStreamCap(carrier.accountCount, carrier.projectCount);
    const hardCap = hardTreeStreamCap(carrier.accountCount);
    const hasCustomCap = streamCap > 0;
    const effCap = hasCustomCap ? Math.max(1, Math.min(streamCap, hardCap)) : recCap;
    const isOverCap = effCap > recCap;
    const isManual = concurrencyMode === 'manual';
    const lockedVal = concurrency || 0;
    const manualVal = Math.max(1, concurrency || 1);
    const calAt = calibratedAt ? new Date(calibratedAt).toLocaleString() : '';
    const isFinalized = Boolean(calAt) || lockedVal >= effCap;
    const recommendedManual =
      concurrency > 0
        ? Math.min(concurrency, effCap)
        : Math.min(effCap, carrier.accountCount <= 1 ? 8 : Math.max(16, carrier.accountCount * 2));

    let warningText = '';
    if (isManual && manualVal > effCap) {
      warningText = `超过当前上限 ${effCap} 流，运行时将截断至 ${effCap} 流`;
    } else if (isOverCap || (isManual && manualVal > recCap)) {
      warningText = `高于推荐上限 ${recCap} 流，可能触发单号或单项目 QPS 退避`;
    }

    return (
      <FormRow label={label} tip={tip} group>
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className={segmentWrapCls}>
              <button
                type="button"
                onClick={() => onModeChange('auto', recommendedManual)}
                className={segmentBtnCls(!isManual)}
              >
                自动探顶
              </button>
              <button
                type="button"
                onClick={() => onModeChange('manual', recommendedManual)}
                className={segmentBtnCls(isManual)}
              >
                手动指定
              </button>
            </div>
            <button
              type="button"
              onClick={() => setCapOpen((v) => !v)}
              className="text-xs text-slate-500 dark:text-zinc-400 hover:text-slate-800 dark:hover:text-zinc-200 transition-colors"
            >
              高级上限 {capOpen ? '▾' : '▸'}
            </button>
          </div>

          {!isManual ? (
            <div className="flex flex-wrap items-center justify-between gap-2 text-[13px] text-slate-700 dark:text-zinc-200">
              {lockedVal > 0 ? (
                <>
                  <div className="min-w-0" title={calAt ? `校对于 ${calAt}` : undefined}>
                    {isFinalized ? (
                      <span>
                        已锁定 <span className="font-mono font-medium">{lockedVal}</span> 流 · 均摊{' '}
                        <span className="font-mono font-medium">
                          {formatPerAccountLoad(lockedVal, carrier.accountCount)}
                        </span>
                      </span>
                    ) : (
                      <span>
                        保底生效 <span className="font-mono font-medium">{lockedVal}</span> 流 · 上限{' '}
                        <span className="font-mono">{effCap}</span> 流 · 均摊{' '}
                        <span className="font-mono font-medium">
                          {formatPerAccountLoad(lockedVal, carrier.accountCount)}
                        </span>
                      </span>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5">
                    {!isFinalized && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={onContinueCalibrate}
                        className={inlineActionBtnCls}
                      >
                        继续探顶
                      </button>
                    )}
                    <button type="button" onClick={onResetLock} className={inlineActionBtnCls}>
                      重置锁定
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={onRecalibrate}
                      className={inlineActionBtnCls}
                    >
                      {isFinalized ? '重新校对' : '从头重校'}
                    </button>
                  </div>
                </>
              ) : (
                <div className="text-xs text-slate-600 dark:text-zinc-300">
                  待首次探顶 · 最高 <span className="font-mono font-medium">{effCap}</span> 流
                </div>
              )}
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="number"
                aria-label="手动指定拉取流数"
                min={1}
                max={effCap}
                value={manualVal}
                onChange={(e) => onConcurrencyChange(Math.max(1, Number(e.target.value) || 1))}
                className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
              />
              <span className="text-xs text-slate-500 dark:text-zinc-400">
                流 · 均摊{' '}
                <span className="font-mono text-slate-700 dark:text-zinc-200">
                  {formatPerAccountLoad(manualVal, carrier.accountCount)}
                </span>{' '}
                · 上限 {effCap} 流
              </span>
            </div>
          )}

          {capOpen && (
            <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
              <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={hasCustomCap}
                  onChange={(e) => onStreamCapChange(e.target.checked ? recCap : 0)}
                  className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                />
                <span>自定义流上限</span>
              </label>
              {hasCustomCap && (
                <div className="flex items-center gap-1.5">
                  <input
                    type="number"
                    aria-label="自定义拉取流上限"
                    min={1}
                    max={hardCap}
                    value={streamCap}
                    onChange={(e) =>
                      onStreamCapChange(Math.max(1, Math.min(hardCap, Number(e.target.value) || 1)))
                    }
                    className={`${inputCls} w-20 lg:h-7 font-mono text-xs`}
                  />
                  <span className="text-slate-400">流（硬上限 {hardCap}）</span>
                </div>
              )}
            </div>
          )}

          {warningText && (
            <div className="text-xs text-amber-600 dark:text-amber-400">{warningText}</div>
          )}

          <div className="text-xs text-slate-500 dark:text-zinc-400">
            载体：{formatCarrierCaption(carrier)} · 推荐上限{' '}
            <span className="font-mono">{recCap}</span> 流
            {totalNodesLabel ? ` · 约 ${totalNodesLabel} 节点` : ''}
          </div>
        </div>
      </FormRow>
    );
  }

  if (props.mode === 'meta_stream' && props.direction === 'download') {
    const {
      label,
      tip,
      carrier,
      isLocalMount,
      streams,
      streamCap,
      onStreamsChange,
      onStreamCapChange,
    } = props;

    const recCap = recommendedMetaDownloadStreamCap(carrier.accountCount, carrier.projectCount);
    const hardCap = hardMetaDownloadStreamCap(carrier.accountCount);
    const hasCustomCap = streamCap > 0;
    const effCap = isLocalMount
      ? 16
      : hasCustomCap
      ? Math.max(1, Math.min(streamCap, hardCap))
      : recCap;
    const isAuto = !streams || streams <= 0;
    const autoEff = autoMetaDownloadStreams(
      carrier.accountCount,
      carrier.projectCount,
      isLocalMount,
      streamCap
    );
    const activeStreams = isAuto ? autoEff : Math.min(streams, effCap);
    const showOverWarning = !isLocalMount && (effCap > recCap || (!isAuto && streams > recCap));

    return (
      <FormRow label={label} tip={tip} group>
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className={segmentWrapCls}>
              <button
                type="button"
                onClick={() => onStreamsChange(0)}
                className={segmentBtnCls(isAuto)}
              >
                自动适配
              </button>
              <button
                type="button"
                onClick={() => onStreamsChange(isAuto ? autoEff : streams)}
                className={segmentBtnCls(!isAuto)}
              >
                手动指定
              </button>
            </div>
            {!isLocalMount && (
              <button
                type="button"
                onClick={() => setCapOpen((v) => !v)}
                className="text-xs text-slate-500 dark:text-zinc-400 hover:text-slate-800 dark:hover:text-zinc-200 transition-colors"
              >
                高级上限 {capOpen ? '▾' : '▸'}
              </button>
            )}
          </div>

          {isAuto ? (
            <div className="text-[13px] text-slate-700 dark:text-zinc-200">
              当前自动 <span className="font-mono font-medium">{autoEff}</span> 流
              {!isLocalMount && (
                <>
                  {' '}
                  · 均摊{' '}
                  <span className="font-mono font-medium">
                    {formatPerAccountLoad(activeStreams, carrier.accountCount)}
                  </span>
                </>
              )}
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="number"
                aria-label="手动指定下载流数"
                min={1}
                max={effCap}
                value={streams}
                onChange={(e) => onStreamsChange(Math.max(1, Number(e.target.value) || 1))}
                className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
              />
              <span className="text-xs text-slate-500 dark:text-zinc-400">
                流
                {!isLocalMount && (
                  <>
                    {' '}
                    · 均摊{' '}
                    <span className="font-mono text-slate-700 dark:text-zinc-200">
                      {formatPerAccountLoad(activeStreams, carrier.accountCount)}
                    </span>
                  </>
                )}{' '}
                · 上限 {effCap} 流
              </span>
            </div>
          )}

          {!isLocalMount && capOpen && (
            <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
              <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={hasCustomCap}
                  onChange={(e) => onStreamCapChange(e.target.checked ? recCap : 0)}
                  className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                />
                <span>自定义下载流上限</span>
              </label>
              {hasCustomCap && (
                <div className="flex items-center gap-1.5">
                  <input
                    type="number"
                    aria-label="自定义下载流上限"
                    min={1}
                    max={hardCap}
                    value={streamCap}
                    onChange={(e) =>
                      onStreamCapChange(Math.max(1, Math.min(hardCap, Number(e.target.value) || 1)))
                    }
                    className={`${inputCls} w-20 lg:h-7 font-mono text-xs`}
                  />
                  <span className="text-slate-400">流（硬上限 {hardCap}）</span>
                </div>
              )}
            </div>
          )}

          {showOverWarning && (
            <div className="text-xs text-amber-600 dark:text-amber-400">
              高于推荐上限 {recCap} 流可能受本地 IOPS 或单项目 QPS 限制
            </div>
          )}

          <div className="text-xs text-slate-500 dark:text-zinc-400">
            {isLocalMount ? (
              '本地挂载复制默认 4 流，切至 Google Drive API 可按载体并发'
            ) : (
              <>
                载体：{formatCarrierCaption(carrier)} · 推荐上限{' '}
                <span className="font-mono">{recCap}</span> 流
              </>
            )}
          </div>
        </div>
      </FormRow>
    );
  }

  if (props.mode === 'meta_stream' && props.direction === 'upload') {
    const {
      label,
      tip,
      writableCount,
      streams,
      streamCap,
      onStreamsChange,
      onStreamCapChange,
    } = props;

    const effN = Math.max(1, writableCount);
    const recCap = recommendedCloudWriteStreamCap(effN);
    const hardCap = hardCloudWriteStreamCap(effN);
    const hasCustomCap = streamCap > 0;
    const effCap = hasCustomCap ? Math.max(1, Math.min(streamCap, hardCap)) : recCap;
    const isAuto = !streams || streams <= 0;
    const autoEff = autoCloudWriteStreams(effN, streamCap);
    const activeStreams = isAuto ? autoEff : Math.min(streams, effCap);
    const showOverWarning = effCap > recCap || (!isAuto && streams > recCap);

    return (
      <FormRow label={label} tip={tip} group>
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className={segmentWrapCls}>
              <button
                type="button"
                onClick={() => onStreamsChange(0)}
                className={segmentBtnCls(isAuto)}
              >
                自动适配
              </button>
              <button
                type="button"
                onClick={() => onStreamsChange(isAuto ? autoEff : streams)}
                className={segmentBtnCls(!isAuto)}
              >
                手动指定
              </button>
            </div>
            <button
              type="button"
              onClick={() => setCapOpen((v) => !v)}
              className="text-xs text-slate-500 dark:text-zinc-400 hover:text-slate-800 dark:hover:text-zinc-200 transition-colors"
            >
              高级上限 {capOpen ? '▾' : '▸'}
            </button>
          </div>

          {isAuto ? (
            <div className="text-[13px] text-slate-700 dark:text-zinc-200">
              当前自动 <span className="font-mono font-medium">{autoEff}</span> 流 · 均摊{' '}
              <span className="font-mono font-medium">
                {formatPerAccountLoad(activeStreams, effN)}
              </span>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="number"
                aria-label="手动指定上传流数"
                min={1}
                max={effCap}
                value={streams}
                onChange={(e) => onStreamsChange(Math.max(1, Number(e.target.value) || 1))}
                className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
              />
              <span className="text-xs text-slate-500 dark:text-zinc-400">
                流 · 均摊{' '}
                <span className="font-mono text-slate-700 dark:text-zinc-200">
                  {formatPerAccountLoad(activeStreams, effN)}
                </span>{' '}
                · 上限 {effCap} 流
              </span>
            </div>
          )}

          {capOpen && (
            <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
              <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={hasCustomCap}
                  onChange={(e) => onStreamCapChange(e.target.checked ? recCap : 0)}
                  className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                />
                <span>自定义上传流上限</span>
              </label>
              {hasCustomCap && (
                <div className="flex items-center gap-1.5">
                  <input
                    type="number"
                    aria-label="自定义上传流上限"
                    min={1}
                    max={hardCap}
                    value={streamCap}
                    onChange={(e) =>
                      onStreamCapChange(Math.max(1, Math.min(hardCap, Number(e.target.value) || 1)))
                    }
                    className={`${inputCls} w-20 lg:h-7 font-mono text-xs`}
                  />
                  <span className="text-slate-400">流（硬上限 {hardCap}）</span>
                </div>
              )}
            </div>
          )}

          {showOverWarning && (
            <div className="text-xs text-amber-600 dark:text-amber-400">
              高于推荐上限 {recCap} 流易逼近共享盘写锁上限（约 7.5 次/s）
            </div>
          )}

          <div className="text-xs text-slate-500 dark:text-zinc-400">
            可写载体：约 <span className="font-mono">{effN}</span> 个账号 · 推荐上限{' '}
            <span className="font-mono">{recCap}</span> 流
          </div>
        </div>
      </FormRow>
    );
  }

  // mode === 'dedupe_write'
  const {
    label,
    tip,
    writableCount,
    concurrency,
    allowOverCap,
    writeSourceDesc,
    writeBlocked,
    poolSelector,
    onConcurrencyChange,
    onAllowOverCapChange,
  } = props;

  const effN = Math.max(1, writableCount);
  const recWriteCap = recommendedCloudWriteStreamCap(effN);
  const hardWriteCap = hardCloudWriteStreamCap(effN);
  const autoWrite = autoCloudWriteStreams(effN);
  const effWriteCap = allowOverCap ? hardWriteCap : recWriteCap;
  const isAuto = !concurrency || concurrency <= 0;
  const activeWrite = isAuto ? autoWrite : Math.min(concurrency, effWriteCap);

  let warningText = '';
  if (!isAuto && concurrency > recWriteCap && !allowOverCap) {
    warningText = `超过当前上限 ${recWriteCap} 流，运行时将截断至 ${recWriteCap} 流；如需超配请展开「高级上限」启用「允许超过推荐上限」`;
  } else if (!isAuto && concurrency > hardWriteCap) {
    warningText = `超过硬上限 ${hardWriteCap} 流，运行时将截断至 ${hardWriteCap} 流`;
  } else if (allowOverCap || (!isAuto && concurrency > recWriteCap)) {
    warningText = `高于推荐上限 ${recWriteCap} 流易触发共享盘写锁冲突或退避`;
  }

  return (
    <FormRow label={label} tip={tip} group>
      <div className="space-y-2">
        {poolSelector}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className={segmentWrapCls}>
            <button
              type="button"
              onClick={() => onConcurrencyChange(0)}
              className={segmentBtnCls(isAuto)}
            >
              自动适配
            </button>
            <button
              type="button"
              onClick={() => onConcurrencyChange(isAuto ? autoWrite : concurrency)}
              className={segmentBtnCls(!isAuto)}
            >
              手动指定
            </button>
          </div>
          <button
            type="button"
            onClick={() => setCapOpen((v) => !v)}
            className="text-xs text-slate-500 dark:text-zinc-400 hover:text-slate-800 dark:hover:text-zinc-200 transition-colors"
          >
            高级上限 {capOpen ? '▾' : '▸'}
          </button>
        </div>

        {isAuto ? (
          <div className="text-[13px] text-slate-700 dark:text-zinc-200">
            当前自动 <span className="font-mono font-medium">{autoWrite}</span> 流 · 均摊{' '}
            <span className="font-mono font-medium">
              {formatPerAccountLoad(activeWrite, effN)}
            </span>
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="number"
              aria-label="手动指定写入流数"
              min={1}
              max={effWriteCap}
              value={concurrency}
              onChange={(e) => onConcurrencyChange(Math.max(1, Number(e.target.value) || 1))}
              className={`${inputCls} w-24 lg:h-8 font-mono text-xs`}
            />
            <span className="text-xs text-slate-500 dark:text-zinc-400">
              流 · 均摊{' '}
              <span className="font-mono text-slate-700 dark:text-zinc-200">
                {formatPerAccountLoad(activeWrite, effN)}
              </span>{' '}
              · 上限 {effWriteCap} 流
            </span>
          </div>
        )}

        {capOpen && (
          <div className="flex flex-wrap items-center gap-2 pt-0.5 text-xs text-slate-600 dark:text-zinc-300">
            <label className="inline-flex items-center gap-1.5 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={allowOverCap}
                onChange={(e) => onAllowOverCapChange(e.target.checked)}
                className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
              />
              <span>允许超过推荐上限（最高 {hardWriteCap} 流）</span>
            </label>
          </div>
        )}

        {warningText && (
          <div className="text-xs text-amber-600 dark:text-amber-400">
            {warningText}
          </div>
        )}

        <div
          className={`text-xs ${
            writeBlocked
              ? 'text-amber-600 dark:text-amber-400'
              : 'text-slate-500 dark:text-zinc-400'
          }`}
        >
          {writeSourceDesc} · 推荐上限 <span className="font-mono">{recWriteCap}</span> 流
        </div>
      </div>
    </FormRow>
  );
}
