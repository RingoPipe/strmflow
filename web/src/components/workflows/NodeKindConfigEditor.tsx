import { Copy, RefreshCw } from 'lucide-react';
import type { AppConfig, DriveRecord, SyncTask, WorkflowNode } from '../../types';
import { Switch, btnGhostCls, inputCls, selectCls, textareaCls } from '../UiPrimitives';

export function NodeKindConfigEditor({
  selectedNode,
  config,
  drives,
  tasks,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onUpdateConfig,
  onCopyWebhook,
  onRotateWebhookToken,
}: {
  selectedNode: WorkflowNode;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
  onCopyWebhook: () => void;
  onRotateWebhookToken: () => void;
}) {
  switch (selectedNode.kind) {
    case 'trigger_cron':
      return (
        <div className="space-y-2">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              5 段 Cron 表达式（分 时 日 月 周，本地时区）
            </label>
            <input
              value={selectedNode.config.cron || ''}
              onChange={(e) => onUpdateConfig({ cron: e.target.value })}
              placeholder="0 3 * * *"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <div className="flex flex-wrap gap-1">
            {[
              { label: '每晚 03:00', val: '0 3 * * *' },
              { label: '每 6 小时', val: '0 */6 * * *' },
              { label: '每周日 04:00', val: '0 4 * * 0' },
              { label: '每 30 分钟', val: '*/30 * * * *' },
            ].map((p) => (
              <button
                key={p.val}
                type="button"
                onClick={() => onUpdateConfig({ cron: p.val })}
                className="rounded border border-slate-200 dark:border-zinc-700 px-2 py-0.5 text-[10px] text-slate-600 dark:text-zinc-300 hover:border-blue-400"
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>
      );

    case 'trigger_webhook':
      return (
        <div className="space-y-2">
          <label className="block text-[11px] font-medium text-ink-muted">
            专属触发接口（无需登录 Cookie，凭 token 鉴权）
          </label>
          <div className="flex gap-1">
            <input
              readOnly
              value={webhookUrl}
              className={`${inputCls} font-mono text-[11px] bg-slate-50 dark:bg-zinc-950`}
            />
            {visibleWebhookToken && (
              <button
                type="button"
                onClick={onCopyWebhook}
                className={btnGhostCls}
                title="复制触发地址"
              >
                <Copy className="h-3.5 w-3.5" />
              </button>
            )}
            <button
              type="button"
              disabled={rotatingToken}
              onClick={onRotateWebhookToken}
              className={btnGhostCls}
              title="重置 Webhook 密钥"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`} />
            </button>
          </div>
          <p className="text-[11px] text-ink-muted">
            {visibleWebhookToken
              ? '当前密钥仅展示一次，请及时复制保存。'
              : '已有密钥已隐藏，留空保存不会清除；点击右侧按钮可重置生成新密钥。'}{' '}
            支持 POST JSON 请求体，下游条件节点和通知模板可通过 <code>{'{{payload}}'}</code>{' '}
            引用；加 <code>&amp;async=true</code> 可异步立即返回。
          </p>
        </div>
      );

    case 'trigger_event':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              监听内部事件
            </label>
            <select
              value={selectedNode.config.event_type || 'drive_push_completed'}
              onChange={(e) => onUpdateConfig({ event_type: e.target.value })}
              className={selectCls}
            >
              <option value="drive_push_completed">网盘 Push / 增量同步完成</option>
              <option value="task_completed">指定同步任务完成</option>
              <option value="circuit_breaker_triggered">防炸库熔断告警触发</option>
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              限定网盘（留空不限）
            </label>
            <select
              value={selectedNode.config.drive_id || ''}
              onChange={(e) => onUpdateConfig({ drive_id: e.target.value })}
              className={selectCls}
            >
              <option value="">任意网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              限定同步任务（留空不限）
            </label>
            <select
              value={selectedNode.config.task_id || ''}
              onChange={(e) => onUpdateConfig({ task_id: e.target.value })}
              className={selectCls}
            >
              <option value="">任意任务</option>
              {tasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </div>
        </div>
      );

    case 'condition':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              分支条件规则（满足走绿 T，不满足走橙 F）
            </label>
            <select
              value={selectedNode.config.rule || 'prev_has_changes'}
              onChange={(e) => onUpdateConfig({ rule: e.target.value })}
              className={selectCls}
            >
              <option value="prev_has_changes">上游产生了新增或删除变更</option>
              <option value="prev_strm_created_gte">上游新建 STRM 数量 ≥ 阈值</option>
              <option value="prev_dedupe_found">上游检测到重名/空项 ≥ 阈值</option>
              <option value="prev_errors_empty">上游全部执行成功（无报错）</option>
              <option value="payload_contains">Webhook 入参包含关键词</option>
              <option value="always_true">恒为 True（调试）</option>
            </select>
          </div>
          {(selectedNode.config.rule === 'prev_strm_created_gte' ||
            selectedNode.config.rule === 'prev_dedupe_found') && (
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">数量阈值</label>
              <input
                type="number"
                min={1}
                value={selectedNode.config.threshold ?? 1}
                onChange={(e) => onUpdateConfig({ threshold: Number(e.target.value) || 1 })}
                className={inputCls}
              />
            </div>
          )}
          {selectedNode.config.rule === 'payload_contains' && (
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                匹配关键词
              </label>
              <input
                value={selectedNode.config.keyword || ''}
                onChange={(e) => onUpdateConfig({ keyword: e.target.value })}
                placeholder="例如 anime"
                className={inputCls}
              />
            </div>
          )}
        </div>
      );

    case 'delay':
      return (
        <div>
          <label className="block text-[11px] font-medium text-ink-muted mb-1">
            等待秒数（0 ~ 3600）
          </label>
          <input
            type="number"
            min={0}
            max={3600}
            value={selectedNode.config.seconds ?? 5}
            onChange={(e) => onUpdateConfig({ seconds: Number(e.target.value) || 0 })}
            className={inputCls}
          />
        </div>
      );

    case 'drive_pull_tree':
    case 'drive_incremental':
    case 'drive_dedupe':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">目标网盘</label>
            <select
              value={selectedNode.config.drive_id || ''}
              onChange={(e) => onUpdateConfig({ drive_id: e.target.value })}
              className={selectCls}
            >
              <option value="">请选择网盘</option>
              {drives.map((d) => (
                <option key={d.drive_id} value={d.drive_id}>
                  {d.drive_name}
                </option>
              ))}
            </select>
          </div>
          {selectedNode.kind === 'drive_incremental' && (
            <Switch
              checked={Boolean(selectedNode.config.dry_run)}
              onChange={(v) => onUpdateConfig({ dry_run: v })}
              label="演练模式 (Dry-Run)"
            />
          )}
          {selectedNode.kind === 'drive_dedupe' && (
            <>
              <div>
                <label className="block text-[11px] font-medium text-ink-muted mb-1">
                  限定目录前缀（留空整盘）
                </label>
                <input
                  value={selectedNode.config.path_prefix || ''}
                  onChange={(e) => onUpdateConfig({ path_prefix: e.target.value })}
                  placeholder="例如 /_strmflow_e2e_test"
                  className={`${inputCls} font-mono text-xs`}
                />
              </div>
              <div>
                <label className="block text-[11px] font-medium text-ink-muted mb-1">
                  同名不同大小策略
                </label>
                <select
                  value={selectedNode.config.size_mismatch_policy || 'keep_largest'}
                  onChange={(e) => onUpdateConfig({ size_mismatch_policy: e.target.value })}
                  className={selectCls}
                >
                  <option value="keep_largest">保留最大份（推荐）</option>
                  <option value="rename_keep_all">改名全部保留</option>
                  <option value="skip">跳过，暂不处理</option>
                </select>
              </div>
              <Switch
                checked={selectedNode.config.dry_run !== false}
                onChange={(v) => onUpdateConfig({ dry_run: v })}
                label="仅预览 (Dry-Run)"
              />
              <Switch
                checked={selectedNode.config.clean_zero_byte_files !== false}
                onChange={(v) => onUpdateConfig({ clean_zero_byte_files: v })}
                label="清理 0 字节空文件"
              />
              <Switch
                checked={selectedNode.config.clean_empty_dirs !== false}
                onChange={(v) => onUpdateConfig({ clean_empty_dirs: v })}
                label="清理空目录"
              />
            </>
          )}
        </div>
      );

    case 'task_sync':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              目标同步任务
            </label>
            <select
              value={selectedNode.config.task_id || ''}
              onChange={(e) => onUpdateConfig({ task_id: e.target.value })}
              className={selectCls}
            >
              <option value="">请选择同步任务</option>
              {tasks.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">执行模式</label>
            <select
              value={selectedNode.config.mode || 'full_tree'}
              onChange={(e) => onUpdateConfig({ mode: e.target.value })}
              className={selectCls}
            >
              <option value="full_tree">树同步（按本地目录树快照对账）</option>
              <option value="incremental_api">增量同步（拉取云端最新变更）</option>
              <option value="full_local">扫本地（遍历本地挂载目录）</option>
            </select>
          </div>
          {(selectedNode.config.mode || 'full_tree') === 'full_tree' && (
            <div>
              <label className="block text-[11px] font-medium text-ink-muted mb-1">
                重名目录 / 文件冲突策略
              </label>
              <select
                value={selectedNode.config.duplicate_policy || 'skip'}
                onChange={(e) => onUpdateConfig({ duplicate_policy: e.target.value })}
                className={selectCls}
              >
                <option value="skip">跳过重名冲突（推荐，避免坏 STRM）</option>
                <option value="force_generate">忽视警告，强制生成</option>
              </select>
            </div>
          )}
          <Switch
            checked={Boolean(selectedNode.config.dry_run)}
            onChange={(v) => onUpdateConfig({ dry_run: v })}
            label="演练模式 (Dry-Run)"
          />
        </div>
      );

    case 'rclone_refresh':
      return (
        <div>
          <label className="block text-[11px] font-medium text-ink-muted mb-1">
            刷新目录路径（留空全盘刷新）
          </label>
          <input
            value={selectedNode.config.path || ''}
            onChange={(e) => onUpdateConfig({ path: e.target.value })}
            placeholder="留空 = 全盘刷新，或填 /pilipili2/pilipili/动漫"
            className={`${inputCls} font-mono text-xs`}
          />
        </div>
      );

    case 'emby_refresh':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">Emby 服务器</label>
            <select
              value={selectedNode.config.server_id || ''}
              onChange={(e) => onUpdateConfig({ server_id: e.target.value })}
              className={selectCls}
            >
              <option value="">全部已启用服务器</option>
              {config.emby_servers.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              刷新目录或文件路径
            </label>
            <input
              value={selectedNode.config.target_path || ''}
              onChange={(e) => onUpdateConfig({ target_path: e.target.value })}
              placeholder="/Media/strm/日本动画新番"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <Switch
            checked={Boolean(selectedNode.config.replace_all_metadata)}
            onChange={(v) => onUpdateConfig({ replace_all_metadata: v })}
            label="覆盖元数据"
          />
          <Switch
            checked={Boolean(selectedNode.config.replace_all_images)}
            onChange={(v) => onUpdateConfig({ replace_all_images: v })}
            label="重刷海报图"
          />
        </div>
      );

    case 'notify_message':
      return (
        <div className="space-y-2.5">
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">通知标题</label>
            <input
              value={selectedNode.config.title || ''}
              onChange={(e) => onUpdateConfig({ title: e.target.value })}
              className={inputCls}
            />
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              通知正文（可用变量：
              {'{{workflow_name}} {{summary}} {{strm_created}} {{strm_deleted}}'}）
            </label>
            <textarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 text-xs`}
            />
          </div>
        </div>
      );

    case 'http_request':
      return (
        <div className="space-y-2.5">
          <div className="grid grid-cols-[90px_1fr] gap-1.5">
            <select
              value={selectedNode.config.method || 'POST'}
              onChange={(e) => onUpdateConfig({ method: e.target.value })}
              className={selectCls}
            >
              <option value="POST">POST</option>
              <option value="GET">GET</option>
              <option value="PUT">PUT</option>
            </select>
            <input
              value={selectedNode.config.url || ''}
              onChange={(e) => onUpdateConfig({ url: e.target.value })}
              placeholder="https://example.com/hook"
              className={`${inputCls} font-mono text-xs`}
            />
          </div>
          <div>
            <label className="block text-[11px] font-medium text-ink-muted mb-1">
              JSON 请求体（支持模板变量）
            </label>
            <textarea
              rows={4}
              value={selectedNode.config.body || ''}
              onChange={(e) => onUpdateConfig({ body: e.target.value })}
              className={`${textareaCls} py-1.5 font-mono text-[11px]`}
            />
          </div>
        </div>
      );

    default:
      return null;
  }
}
