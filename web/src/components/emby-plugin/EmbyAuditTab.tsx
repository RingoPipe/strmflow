import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { RefreshCw, SearchCheck, Trash2 } from 'lucide-react';
import type { EmbyServerConfig } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { type EmbyAuditReport, integrationsApi } from '../../api/integrations';
import { fileManagerApi } from '../../api/filemanager';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { useConfirm } from '../ui/confirmContext';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { Panel } from '../ui/Layout';
import { MetaTag, MetricStrip, MetricStripCell, StatusDotLabel } from '../ui/PrecisionPrimitives';
import { ScrollableTable } from '../ui/ScrollableTable';
import { TabPanel, UnderlineTabs } from '../ui/UnderlineTabs';
import {
  btnDangerToolbarCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  tableTdCls,
  tableThCls,
} from '../ui/styles';

type AuditResultTab = 'unindexed' | 'ghost' | 'invalid' | 'dead302';

interface EmbyAuditTabProps {
  servers: EmbyServerConfig[];
  tasks: SyncTask[];
  presetTaskId?: string;
  onClearPresetTaskId?: () => void;
}

function parentDirOfPath(p: string): string {
  const clean = p.replace(/\\/g, '/').replace(/\/+$/, '');
  const idx = clean.lastIndexOf('/');
  return idx > 0 ? clean.slice(0, idx) : clean;
}

function clampAuditNumber(raw: string, min: number, max: number, fallback: number): number {
  const trimmed = raw.trim();
  if (!trimmed) return fallback;
  const n = Number(trimmed);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.floor(n)));
}

function normalizeAuditReport(res: EmbyAuditReport): EmbyAuditReport {
  return {
    ...res,
    scanned_roots: Array.isArray(res?.scanned_roots) ? res.scanned_roots : [],
    server_item_count: Number.isFinite(res?.server_item_count) ? res.server_item_count : 0,
    local_strm_count: Number.isFinite(res?.local_strm_count) ? res.local_strm_count : 0,
    ghost_server_items: Array.isArray(res?.ghost_server_items) ? res.ghost_server_items : [],
    unindexed_local_strms: Array.isArray(res?.unindexed_local_strms)
      ? res.unindexed_local_strms
      : [],
    invalid_strm_files: Array.isArray(res?.invalid_strm_files) ? res.invalid_strm_files : [],
    dead_302_samples: Array.isArray(res?.dead_302_samples) ? res.dead_302_samples : [],
    probe_summary: {
      enabled: Boolean(res?.probe_summary?.enabled),
      sample_limit: res?.probe_summary?.sample_limit ?? 0,
      timeout_ms: res?.probe_summary?.timeout_ms ?? 5000,
      sampled_count: res?.probe_summary?.sampled_count ?? 0,
      ok_2xx_3xx: res?.probe_summary?.ok_2xx_3xx ?? 0,
      broken_4xx_5xx: res?.probe_summary?.broken_4xx_5xx ?? 0,
      timeout_or_network_error: res?.probe_summary?.timeout_or_network_error ?? 0,
      aborted_due_to_429: Boolean(res?.probe_summary?.aborted_due_to_429),
    },
  };
}

export function EmbyAuditTab({
  servers,
  tasks,
  presetTaskId,
  onClearPresetTaskId,
}: EmbyAuditTabProps) {
  const confirmDialog = useConfirm();
  const subTabsPrefix = useId();
  const [serverId, setServerId] = useState<string>(() => servers[0]?.id ?? '');
  const [taskId, setTaskId] = useState<string>(presetTaskId ?? '');
  const [libraryId, setLibraryId] = useState<string>('');
  const [check302, setCheck302] = useState<boolean>(true);
  const [sampleLimit, setSampleLimit] = useState<string>('50');
  const [timeoutMs, setTimeoutMs] = useState<string>('5000');
  const [report, setReport] = useState<EmbyAuditReport | null>(null);
  const [resultTab, setResultTab] = useState<AuditResultTab>('unindexed');
  const [refreshingPath, setRefreshingPath] = useState<string | null>(null);
  const [pruning, setPruning] = useState<boolean>(false);

  const { loading: auditing, run: runAuditReq } = useAbortableRequest();
  const mountedRef = useRef(true);
  const refreshAbortRef = useRef<AbortController | null>(null);
  const refreshingRef = useRef(false);
  const pruningRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      refreshAbortRef.current?.abort();
      refreshAbortRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (!serverId && servers.length > 0) {
      setServerId(servers[0].id);
    } else if (serverId && !servers.some((s) => s.id === serverId)) {
      setServerId(servers[0]?.id ?? '');
    }
  }, [servers, serverId]);

  useEffect(() => {
    if (presetTaskId) {
      setTaskId(presetTaskId);
      onClearPresetTaskId?.();
    }
  }, [presetTaskId, onClearPresetTaskId]);

  const selectedTask = useMemo(() => tasks.find((t) => t.id === taskId) ?? null, [tasks, taskId]);

  const handleRunAudit = async () => {
    if (!serverId) {
      notify('error', '请先添加并选择一个 Emby / Jellyfin 服务器');
      return;
    }
    const clampedSample = clampAuditNumber(sampleLimit, 1, 200, 50);
    const clampedTimeout = clampAuditNumber(timeoutMs, 100, 5000, 5000);
    setSampleLimit(String(clampedSample));
    setTimeoutMs(String(clampedTimeout));
    await runAuditReq(
      (signal) =>
        integrationsApi.auditEmbyServer(
          serverId,
          {
            library_id: libraryId.trim() || undefined,
            task_id: taskId || undefined,
            check_302: check302,
            sample_limit: clampedSample,
            timeout_ms: clampedTimeout,
          },
          { signal }
        ),
      {
        onSuccess: (rawRes) => {
          const res = normalizeAuditReport(rawRes);
          setReport(res);
          if (res.unindexed_local_strms.length > 0) {
            setResultTab('unindexed');
          } else if (res.ghost_server_items.length > 0) {
            setResultTab('ghost');
          } else if (res.dead_302_samples.length > 0) {
            setResultTab('dead302');
          } else if (res.invalid_strm_files.length > 0) {
            setResultTab('invalid');
          }
          notify(
            'success',
            `体检完成：幽灵 ${res.ghost_server_items.length} 条，未入库 ${res.unindexed_local_strms.length} 条，302 死链 ${res.dead_302_samples.length} 条`
          );
        },
        onError: (err) => {
          notify('error', getErrorMessage(err));
        },
      }
    );
  };

  const handleTargetedRefresh = async (targetPath: string) => {
    if (!report || refreshingRef.current) return;
    refreshAbortRef.current?.abort();
    const controller = new AbortController();
    refreshAbortRef.current = controller;
    refreshingRef.current = true;
    setRefreshingPath(targetPath);
    try {
      const res = await integrationsApi.embyForceRefresh(
        {
          server_id: report.server_id,
          target_path: targetPath,
          refresh_mode: 'scan_files',
          replace_all_metadata: false,
          replace_all_images: false,
        },
        { signal: controller.signal }
      );
      if (controller.signal.aborted || !mountedRef.current) return;
      const results = Array.isArray(res?.results) ? res.results : [];
      if (res?.partial_failure || (res?.failed_count ?? 0) > 0) {
        notify('error', results.join('；') || '部分刷新失败');
      } else {
        notify('success', `已触发定向扫库：${targetPath}`);
      }
    } catch (err) {
      const isAbort =
        controller.signal.aborted || (err instanceof DOMException && err.name === 'AbortError');
      if (!isAbort && mountedRef.current) {
        notify('error', getErrorMessage(err));
      }
    } finally {
      if (refreshAbortRef.current === controller) {
        refreshAbortRef.current = null;
      }
      refreshingRef.current = false;
      if (mountedRef.current) {
        setRefreshingPath(null);
      }
    }
  };

  const handleBatchRefreshUnindexed = async () => {
    if (!report || report.unindexed_local_strms.length === 0 || refreshingRef.current) return;
    const uniqueDirs = Array.from(
      new Set(report.unindexed_local_strms.map((item) => parentDirOfPath(item.local_path)))
    ).slice(0, 20);
    refreshAbortRef.current?.abort();
    const controller = new AbortController();
    refreshAbortRef.current = controller;
    refreshingRef.current = true;
    setRefreshingPath('__batch__');
    try {
      let okCount = 0;
      let failedCount = 0;
      let firstError = '';
      for (const dir of uniqueDirs) {
        if (controller.signal.aborted || !mountedRef.current) return;
        const res = await integrationsApi.embyForceRefresh(
          {
            server_id: report.server_id,
            target_path: dir,
            refresh_mode: 'scan_files',
            replace_all_metadata: false,
            replace_all_images: false,
          },
          { signal: controller.signal }
        );
        if (controller.signal.aborted || !mountedRef.current) return;
        const results = Array.isArray(res?.results) ? res.results : [];
        if (res?.partial_failure || (res?.failed_count ?? 0) > 0) {
          failedCount += 1;
          if (!firstError) {
            firstError = results.join('；') || `目录刷新失败：${dir}`;
          }
        } else {
          okCount += 1;
        }
      }
      if (controller.signal.aborted || !mountedRef.current) return;
      if (failedCount > 0 && okCount > 0) {
        notify(
          'error',
          `已刷新 ${okCount} 个目录，${failedCount} 个失败${firstError ? `：${firstError}` : ''}`
        );
      } else if (failedCount > 0) {
        notify('error', firstError || `${failedCount} 个未入库目录定向扫库失败`);
      } else {
        notify('success', `已对 ${okCount} 个未入库目录触发定向扫库`);
      }
    } catch (err) {
      const isAbort =
        controller.signal.aborted || (err instanceof DOMException && err.name === 'AbortError');
      if (!isAbort && mountedRef.current) {
        notify('error', getErrorMessage(err));
      }
    } finally {
      if (refreshAbortRef.current === controller) {
        refreshAbortRef.current = null;
      }
      refreshingRef.current = false;
      if (mountedRef.current) {
        setRefreshingPath(null);
      }
    }
  };

  const handlePruneLocalFiles = async (paths: string[], label: string) => {
    if (paths.length === 0 || pruningRef.current) return;
    pruningRef.current = true;
    try {
      const confirmed = await confirmDialog({
        title: `清理${label}`,
        message: `确认从本地磁盘永久删除这 ${paths.length} 个 .strm 文件？该操作仅删除受限根目录内的本地 .strm 文件，不影响网盘源文件。`,
        confirmLabel: '确认清理',
      });
      if (!confirmed || !mountedRef.current) return;
      setPruning(true);
      const res = await fileManagerApi.fmDelete({
        medium: 'local',
        item_ids: paths,
      });
      if (!mountedRef.current) return;
      const errors = Array.isArray(res?.errors) ? res.errors : [];
      const messages = Array.isArray(res?.messages) ? res.messages : [];
      if ((res?.failed ?? 0) > 0) {
        const detail = errors[0] || '部分文件清理失败';
        notify(
          'error',
          (res?.succeeded ?? 0) > 0
            ? `已清理 ${res.succeeded} 个，失败 ${res.failed} 个（请重新体检同步列表）：${detail}`
            : detail
        );
        return;
      }
      notify(
        'success',
        messages[0] || `已清理 ${res?.succeeded || paths.length} 个本地 .strm 文件`
      );
      const deletedSet = new Set(paths);
      setReport((prev) =>
        prev
          ? {
              ...prev,
              unindexed_local_strms: prev.unindexed_local_strms.filter(
                (item) => !deletedSet.has(item.local_path)
              ),
              invalid_strm_files: prev.invalid_strm_files.filter(
                (item) => !deletedSet.has(item.local_path)
              ),
            }
          : prev
      );
    } catch (err) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(err));
      }
    } finally {
      pruningRef.current = false;
      if (mountedRef.current) {
        setPruning(false);
      }
    }
  };

  return (
    <div className="space-y-5">
      <Panel title="媒体库与本地 STRM 一致性体检">
        <div className="max-w-3xl space-y-1">
          <FormRow label="目标服务器" required>
            <FieldSelect
              value={serverId}
              onChange={(e) => setServerId(e.target.value)}
              className={`${inputCls} max-w-sm`}
            >
              {servers.length === 0 ? (
                <option value="">暂未配置服务器</option>
              ) : (
                servers.map((srv) => (
                  <option key={srv.id} value={srv.id}>
                    {srv.name} ({srv.server_type === 'jellyfin' ? 'Jellyfin' : 'Emby'})
                  </option>
                ))
              )}
            </FieldSelect>
          </FormRow>
          <FormRow
            label="按同步任务筛选"
            tip="可选：限定体检范围为指定同步任务的本地 STRM 输出根目录"
          >
            <FieldSelect
              value={taskId}
              onChange={(e) => setTaskId(e.target.value)}
              className={`${inputCls} max-w-md`}
            >
              <option value="">全部已配置 STRM 根目录</option>
              {tasks.map((task) => (
                <option key={task.id} value={task.id}>
                  {task.name} ({task.strm_output_dir || '默认输出目录'})
                </option>
              ))}
            </FieldSelect>
            {selectedTask?.strm_output_dir && (
              <p className="mt-1 font-mono text-[11px] text-ink-muted">
                范围根目录：{selectedTask.strm_output_dir}
              </p>
            )}
          </FormRow>
          <FormRow label="媒体库 ID (可选)" tip="留空则审计全部媒体库；填入 ParentId 可限定单个库">
            <FieldInput
              value={libraryId}
              onChange={(e) => setLibraryId(e.target.value)}
              placeholder="例如：f137a2dd21bbc1b99aa5c0f6bf02a805"
              className={`${inputCls} font-mono text-xs max-w-md`}
            />
          </FormRow>
          <FormRow
            label="302 播放链路抽检"
            tip="以受控并发（最多 4 并发、单次上限 200 条、连续 2 次 HTTP 429 自动熔断）发送 HTTP HEAD 验证直链可达性"
            group
          >
            <div className="flex flex-wrap items-center gap-4 pt-1">
              <Switch checked={check302} onChange={setCheck302} label="启用 HTTP HEAD 抽检" />
              {check302 && (
                <>
                  <label className="inline-flex items-center gap-1.5 text-xs text-ink-secondary whitespace-nowrap">
                    <span>抽检上限</span>
                    <input
                      type="number"
                      min={1}
                      max={200}
                      value={sampleLimit}
                      onChange={(e) => setSampleLimit(e.target.value)}
                      onBlur={() =>
                        setSampleLimit(String(clampAuditNumber(sampleLimit, 1, 200, 50)))
                      }
                      className={`${inputCls} font-mono text-xs w-20`}
                    />
                  </label>
                  <label className="inline-flex items-center gap-1.5 text-xs text-ink-secondary whitespace-nowrap">
                    <span>超时 (ms)</span>
                    <input
                      type="number"
                      min={100}
                      max={5000}
                      step={100}
                      value={timeoutMs}
                      onChange={(e) => setTimeoutMs(e.target.value)}
                      onBlur={() =>
                        setTimeoutMs(String(clampAuditNumber(timeoutMs, 100, 5000, 5000)))
                      }
                      className={`${inputCls} font-mono text-xs w-24`}
                    />
                  </label>
                </>
              )}
            </div>
          </FormRow>
          <div className="pt-3 flex items-center gap-2">
            <button
              type="button"
              disabled={auditing || servers.length === 0}
              aria-busy={auditing || undefined}
              onClick={() => void handleRunAudit()}
              className={btnPrimaryCls}
            >
              <SearchCheck className="h-3.5 w-3.5" aria-hidden="true" />
              {auditing ? '体检中...' : '开始媒体库体检'}
            </button>
          </div>
        </div>
      </Panel>

      {report && (
        <>
          <MetricStrip columns={4}>
            <MetricStripCell
              label="已入库 / 本地 STRM"
              value={
                <span className="tabular-nums">
                  {report.server_item_count}
                  <span className="text-xs font-normal text-ink-muted">
                    {' '}
                    / {report.local_strm_count}
                  </span>
                </span>
              }
              sub={`${report.server_name} (${report.server_type === 'jellyfin' ? 'Jellyfin' : 'Emby'})`}
            />
            <MetricStripCell
              label="服务端幽灵条目"
              value={<span className="tabular-nums">{report.ghost_server_items.length}</span>}
              right={
                <StatusDotLabel
                  tone={report.ghost_server_items.length > 0 ? 'warn' : 'good'}
                  label={report.ghost_server_items.length > 0 ? '有漂移' : '一致'}
                />
              }
              sub="库内存在但本地缺失"
            />
            <MetricStripCell
              label="未入库 / 无效 STRM"
              value={
                <span className="tabular-nums">
                  {report.unindexed_local_strms.length}
                  <span className="text-xs font-normal text-ink-muted">
                    {' '}
                    / {report.invalid_strm_files.length}
                  </span>
                </span>
              }
              sub="本地存在但库内缺失"
            />
            <MetricStripCell
              label="302 抽检可用 / 死链"
              value={
                <span className="tabular-nums">
                  {report.probe_summary.ok_2xx_3xx}
                  <span className="text-xs font-normal text-ink-muted">
                    {' '}
                    / {report.dead_302_samples.length}
                  </span>
                </span>
              }
              right={
                report.probe_summary.aborted_due_to_429 ? (
                  <StatusDotLabel tone="bad" label="429 熔断" />
                ) : (
                  <StatusDotLabel
                    tone={report.dead_302_samples.length > 0 ? 'warn' : 'good'}
                    label={report.probe_summary.enabled ? '已抽检' : '未启用'}
                  />
                )
              }
              sub={`共抽检 ${report.probe_summary.sampled_count} 条`}
            />
          </MetricStrip>

          <Panel
            noPad
            title="体检漂移与抽检明细"
            right={
              <div className="flex flex-wrap items-center gap-2">
                {resultTab === 'unindexed' && report.unindexed_local_strms.length > 0 && (
                  <>
                    <button
                      type="button"
                      disabled={refreshingPath !== null}
                      aria-busy={refreshingPath === '__batch__' || undefined}
                      onClick={() => void handleBatchRefreshUnindexed()}
                      className={btnSecondaryCls}
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${refreshingPath === '__batch__' ? 'animate-spin' : ''}`}
                        aria-hidden="true"
                      />
                      定向刷新未入库目录
                    </button>
                    <button
                      type="button"
                      disabled={pruning}
                      aria-busy={pruning || undefined}
                      onClick={() =>
                        void handlePruneLocalFiles(
                          report.unindexed_local_strms.map((x) => x.local_path),
                          '未入库孤儿 STRM'
                        )
                      }
                      className={btnDangerToolbarCls}
                    >
                      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                      清理全部孤儿 STRM
                    </button>
                  </>
                )}
                {resultTab === 'invalid' && report.invalid_strm_files.length > 0 && (
                  <button
                    type="button"
                    disabled={pruning}
                    aria-busy={pruning || undefined}
                    onClick={() =>
                      void handlePruneLocalFiles(
                        report.invalid_strm_files.map((x) => x.local_path),
                        '无效 STRM 文件'
                      )
                    }
                    className={btnDangerToolbarCls}
                  >
                    <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                    清理无效 STRM
                  </button>
                )}
              </div>
            }
          >
            <div className="px-4 pt-3">
              <UnderlineTabs
                ariaLabel="体检结果分类"
                idPrefix={subTabsPrefix}
                tabs={[
                  {
                    key: 'unindexed',
                    label: '未入库本地 STRM',
                    count: report.unindexed_local_strms.length,
                  },
                  {
                    key: 'ghost',
                    label: '服务端幽灵条目',
                    count: report.ghost_server_items.length,
                  },
                  {
                    key: 'invalid',
                    label: '无效 STRM 文件',
                    count: report.invalid_strm_files.length,
                  },
                  {
                    key: 'dead302',
                    label: '302 死链抽检',
                    count: report.dead_302_samples.length,
                  },
                ]}
                active={resultTab}
                onChange={setResultTab}
              />
            </div>

            <TabPanel
              id={`${subTabsPrefix}-panel-unindexed`}
              labelledBy={`${subTabsPrefix}-tab-unindexed`}
              hidden={resultTab !== 'unindexed'}
            >
              <ScrollableTable label="未入库本地 STRM 列表">
                <thead>
                  <tr>
                    <th scope="col" className={tableThCls}>
                      本地 STRM 路径
                    </th>
                    <th scope="col" className={tableThCls}>
                      映射后媒体服务器路径
                    </th>
                    <th scope="col" className={`${tableThCls} text-right`}>
                      操作
                    </th>
                  </tr>
                </thead>
                <tbody className="sf-tbody">
                  {report.unindexed_local_strms.length === 0 ? (
                    <tr>
                      <td colSpan={3} className="py-10 text-center text-xs text-ink-muted">
                        未发现未入库的本地 .strm 文件
                      </td>
                    </tr>
                  ) : (
                    report.unindexed_local_strms.map((item) => (
                      <tr key={item.local_path}>
                        <td className={`${tableTdCls} font-mono text-xs break-all`}>
                          {item.local_path}
                        </td>
                        <td className={`${tableTdCls} font-mono text-xs text-ink-muted break-all`}>
                          {item.mapped_server_path}
                        </td>
                        <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                          <div className="inline-flex items-center gap-1.5">
                            <button
                              type="button"
                              disabled={refreshingPath !== null}
                              onClick={() => void handleTargetedRefresh(item.local_path)}
                              className={btnGhostCls}
                            >
                              {refreshingPath === item.local_path ? '刷新中...' : '刷新入库'}
                            </button>
                            <button
                              type="button"
                              disabled={pruning}
                              onClick={() =>
                                void handlePruneLocalFiles([item.local_path], '孤儿 STRM 文件')
                              }
                              className={btnGhostCls}
                            >
                              清理
                            </button>
                          </div>
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </ScrollableTable>
            </TabPanel>

            <TabPanel
              id={`${subTabsPrefix}-panel-ghost`}
              labelledBy={`${subTabsPrefix}-tab-ghost`}
              hidden={resultTab !== 'ghost'}
            >
              <ScrollableTable label="服务端幽灵条目列表">
                <thead>
                  <tr>
                    <th scope="col" className={tableThCls}>
                      名称 / ID
                    </th>
                    <th scope="col" className={tableThCls}>
                      服务端路径
                    </th>
                    <th scope="col" className={tableThCls}>
                      映射本地路径（磁盘缺失）
                    </th>
                  </tr>
                </thead>
                <tbody className="sf-tbody">
                  {report.ghost_server_items.length === 0 ? (
                    <tr>
                      <td colSpan={3} className="py-10 text-center text-xs text-ink-muted">
                        未发现服务端幽灵条目
                      </td>
                    </tr>
                  ) : (
                    report.ghost_server_items.map((item) => (
                      <tr key={`${item.item_id}-${item.server_path}`}>
                        <td className={tableTdCls}>
                          <div className="font-medium text-ink-primary">{item.name || '-'}</div>
                          <div className="font-mono text-[11px] text-ink-muted">{item.item_id}</div>
                        </td>
                        <td className={`${tableTdCls} font-mono text-xs break-all`}>
                          {item.server_path}
                        </td>
                        <td className={`${tableTdCls} font-mono text-xs text-ink-muted break-all`}>
                          {item.mapped_local_path}
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </ScrollableTable>
            </TabPanel>

            <TabPanel
              id={`${subTabsPrefix}-panel-invalid`}
              labelledBy={`${subTabsPrefix}-tab-invalid`}
              hidden={resultTab !== 'invalid'}
            >
              <ScrollableTable label="无效 STRM 文件列表">
                <thead>
                  <tr>
                    <th scope="col" className={tableThCls}>
                      本地 STRM 路径
                    </th>
                    <th scope="col" className={tableThCls}>
                      异常原因
                    </th>
                    <th scope="col" className={`${tableThCls} text-right`}>
                      操作
                    </th>
                  </tr>
                </thead>
                <tbody className="sf-tbody">
                  {report.invalid_strm_files.length === 0 ? (
                    <tr>
                      <td colSpan={3} className="py-10 text-center text-xs text-ink-muted">
                        未发现内容为空或格式无效的 .strm 文件
                      </td>
                    </tr>
                  ) : (
                    report.invalid_strm_files.map((item) => (
                      <tr key={item.local_path}>
                        <td className={`${tableTdCls} font-mono text-xs break-all`}>
                          {item.local_path}
                        </td>
                        <td className={`${tableTdCls} text-xs text-ink-secondary`}>
                          <MetaTag>{item.reason}</MetaTag>
                        </td>
                        <td className={`${tableTdCls} text-right whitespace-nowrap`}>
                          <button
                            type="button"
                            disabled={pruning}
                            onClick={() =>
                              void handlePruneLocalFiles([item.local_path], '无效 STRM 文件')
                            }
                            className={btnGhostCls}
                          >
                            清理
                          </button>
                        </td>
                      </tr>
                    ))
                  )}
                </tbody>
              </ScrollableTable>
            </TabPanel>

            <TabPanel
              id={`${subTabsPrefix}-panel-dead302`}
              labelledBy={`${subTabsPrefix}-tab-dead302`}
              hidden={resultTab !== 'dead302'}
            >
              <>
                {report.probe_summary.aborted_due_to_429 && (
                  <div
                    role="alert"
                    className="mx-4 mt-3 rounded-lg border border-border-default bg-surface-subtle px-3 py-2 text-xs text-ink-secondary"
                  >
                    检测到连续 2 次 HTTP 429 限流响应，已触发风控保护并立即中止剩余 302 抽检。
                  </div>
                )}
                <ScrollableTable label="302 死链抽检结果">
                  <thead>
                    <tr>
                      <th scope="col" className={tableThCls}>
                        本地 STRM 路径
                      </th>
                      <th scope="col" className={tableThCls}>
                        目标 URL
                      </th>
                      <th scope="col" className={tableThCls}>
                        状态 / 错误
                      </th>
                    </tr>
                  </thead>
                  <tbody className="sf-tbody">
                    {report.dead_302_samples.length === 0 ? (
                      <tr>
                        <td colSpan={3} className="py-10 text-center text-xs text-ink-muted">
                          抽检的 302 目标链接全部正常
                        </td>
                      </tr>
                    ) : (
                      report.dead_302_samples.map((sample) => (
                        <tr key={`${sample.local_path}-${sample.target_url}`}>
                          <td className={`${tableTdCls} font-mono text-xs break-all`}>
                            {sample.local_path}
                          </td>
                          <td
                            className={`${tableTdCls} font-mono text-xs text-ink-muted break-all`}
                          >
                            {sample.target_url}
                          </td>
                          <td className={`${tableTdCls} whitespace-nowrap`}>
                            <MetaTag>
                              {sample.status ? `HTTP ${sample.status}` : sample.error || '网络异常'}
                            </MetaTag>
                          </td>
                        </tr>
                      ))
                    )}
                  </tbody>
                </ScrollableTable>
              </>
            </TabPanel>
          </Panel>
        </>
      )}
      <div role="status" aria-live="polite" aria-atomic="true" className="sr-only">
        {auditing
          ? '正在执行媒体库一致性体检'
          : report
            ? `体检完成：幽灵 ${report.ghost_server_items.length} 条，未入库 ${report.unindexed_local_strms.length} 条，302 死链 ${report.dead_302_samples.length} 条`
            : ''}
      </div>
    </div>
  );
}
