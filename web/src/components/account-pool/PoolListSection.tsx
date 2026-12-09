import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  KeyRound,
  Layers,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  ShieldOff,
  Trash2,
  XCircle,
} from 'lucide-react';
import type { GoogleAccount } from '../../types';
import { formatNodeScale } from '../../utils/formatters';
import {
  Panel,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  tableTdCls,
  tableThCls,
} from '../UiPrimitives';
import {
  DriveRoleBadge,
  HealthBadge,
  recommendPoolSizing,
  strategyLabel,
} from './poolScalePresets';
import type { AccountPoolsController } from './useAccountPools';

export function PoolListSection({ ctrl }: { ctrl: AccountPoolsController }) {
  const {
    pools,
    drives,
    healthMap,
    roleMap,
    accountMap,
    testingPoolId,
    setAuditingPool,
    probingRolesPoolId,
    selectedRoleDriveByPool,
    setSelectedRoleDriveByPool,
    collapsedPools,
    togglePoolCollapsed,
    loadingCopyPoolId,
    setEditingPool,
    setDeletingPool,
    setDeletePoolIncludeLocalSas,
    handleOpenCopyEmails,
    handleOpenAuthModal,
    testReports,
    openNewPool,
    handleTestPool,
    handleResetPoolHealth,
    handleProbePoolRoles,
  } = ctrl;

  return (
    <>
      {pools.length === 0 ? (
        <Panel>
          <div className="py-10 text-center space-y-2">
            <Layers className="h-8 w-8 mx-auto text-slate-300 dark:text-zinc-600" />
            <div className="text-sm font-medium text-slate-700 dark:text-zinc-300">
              暂未配置号池分组
            </div>
            <p className="text-xs text-slate-500 dark:text-zinc-400 max-w-md mx-auto">
              可将多个 OAuth 或 Service Account 账号编入同一个号池并绑定到共享盘，实现单号独立限流、全量拉树时间分片并发加速及 429/403 自动故障切换。
            </p>
            <div className="pt-2">
              <button type="button" onClick={openNewPool} className={btnPrimaryCls}>
                <Plus className="h-3.5 w-3.5" /> 创建第一个号池
              </button>
            </div>
          </div>
        </Panel>
      ) : (
        <div className="space-y-4">
          {pools.map((pool) => {
            const members = pool.account_ids
              .map((aid) => accountMap.get(aid))
              .filter(Boolean) as GoogleAccount[];
            const healthyCount = members.filter(
              (m) => (healthMap.get(m.id)?.status || 'healthy') === 'healthy' && m.enabled !== false
            ).length;
            const report = testReports[pool.id];
            const boundDrives = drives.filter((d) => d.pool_id === pool.id);
            const selectableDrives = boundDrives.length > 0 ? boundDrives : drives;
            const activeRoleDriveId =
              selectedRoleDriveByPool[pool.id] || selectableDrives[0]?.drive_id || '';
            const activeRoleDrive = drives.find((d) => d.drive_id === activeRoleDriveId);

            // Compute role breakdown for activeRoleDrive
            let roleMgr = 0;
            let roleCm = 0;
            let roleContrib = 0;
            let roleViewer = 0;
            let roleNoAccess = 0;
            let roleUnknown = 0;
            let writableUnlocked = 0;
            let cloudWritableLocked = 0;
            for (const m of members) {
              const r = activeRoleDriveId
                ? roleMap.get(`${m.id}::${activeRoleDriveId}`)
                : undefined;
              if (!r) {
                roleUnknown++;
              } else {
                if (r.role === 'manager') roleMgr++;
                else if (r.role === 'content_manager') roleCm++;
                else if (r.role === 'contributor') roleContrib++;
                else if (r.role === 'viewer' || r.role === 'commenter') roleViewer++;
                else if (r.role === 'no_access') roleNoAccess++;
                else roleUnknown++;
                if (r.can_trash_move) {
                  if (m.enabled !== false && !m.read_only_lock) writableUnlocked++;
                  else if (m.read_only_lock) cloudWritableLocked++;
                }
              }
            }
            const maxBoundNodes = boundDrives.reduce(
              (acc, d) => Math.max(acc, d.total_nodes || 0),
              0
            );
            const poolRec = maxBoundNodes > 0 ? recommendPoolSizing(maxBoundNodes) : null;
            const isCollapsed = Boolean(collapsedPools[pool.id]);

            return (
              <Panel
                key={pool.id}
                noPad
                collapsed={isCollapsed}
                title={
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      onClick={() => togglePoolCollapsed(pool.id)}
                      aria-expanded={!isCollapsed}
                      title={isCollapsed ? '点击展开号池成员明细' : '点击折叠号池成员明细'}
                      className="inline-flex items-center gap-1.5 rounded-md -ml-1.5 px-1.5 py-0.5 text-left hover:bg-slate-100 dark:hover:bg-zinc-800 transition-colors"
                    >
                      {isCollapsed ? (
                        <ChevronRight className="h-4 w-4 text-slate-400 shrink-0" />
                      ) : (
                        <ChevronDown className="h-4 w-4 text-slate-400 shrink-0" />
                      )}
                      <span className="font-semibold text-slate-900 dark:text-zinc-100">
                        {pool.name}
                      </span>
                    </button>
                    <span className="rounded-full bg-blue-50 dark:bg-blue-950/50 border border-blue-200/80 dark:border-blue-800/70 px-2 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300">
                      {strategyLabel(pool.strategy)}
                    </span>
                    <span className="rounded bg-slate-100 dark:bg-zinc-800 px-1.5 py-0.5 text-[11px] font-mono text-slate-600 dark:text-zinc-300">
                      可用 {healthyCount}/{members.length} · 冷却基准 {pool.cooldown_base_secs}s
                    </span>
                    {boundDrives.length > 0 && (
                      <span
                        title={
                          poolRec
                            ? `已绑定 ${boundDrives.length} 个网盘（最大约 ${formatNodeScale(maxBoundNodes)} 节点）`
                            : `已绑定 ${boundDrives.length} 个网盘`
                        }
                        className="rounded-full bg-indigo-50 dark:bg-indigo-950/50 border border-indigo-200/80 dark:border-indigo-800/70 px-2 py-0.5 text-[11px] text-indigo-700 dark:text-indigo-300"
                      >
                        已绑 {boundDrives.length} 盘
                        {maxBoundNodes > 0 ? ` · 最大 ${formatNodeScale(maxBoundNodes)} 节点` : ''}
                      </span>
                    )}
                    {isCollapsed && (
                      <span className="text-[11px] font-normal text-slate-400 dark:text-zinc-500">
                        已折叠
                      </span>
                    )}
                    {!isCollapsed && pool.description && (
                      <span className="text-xs font-normal text-slate-500 dark:text-zinc-400">
                        {pool.description}
                      </span>
                    )}
                  </div>
                }
                right={
                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      disabled={
                        probingRolesPoolId === pool.id ||
                        members.length === 0 ||
                        drives.length === 0
                      }
                      onClick={() => void handleProbePoolRoles(pool)}
                      title="实时向 Google Drive API 查询每个成员在绑定网盘中的角色（管理员 / 内容管理员 / 贡献者 / 查看者 / 无权限）"
                      className={btnGhostCls}
                    >
                      {probingRolesPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ShieldCheck className="h-3.5 w-3.5 text-indigo-600" />
                      )}
                      检测网盘权限
                    </button>
                    <button
                      type="button"
                      disabled={members.length === 0}
                      onClick={() => handleOpenAuthModal(pool, 'grant')}
                      title="对该号池执行 3 模式批量授权，或打开全链路安全清理（收回共享盘权限 / 清理域名群组 / 删除 GCP 云端 SA / 清理本地记录）"
                      className={btnGhostCls}
                    >
                      <KeyRound className="h-3.5 w-3.5 text-purple-600" />
                      授权与清理
                    </button>
                    <button
                      type="button"
                      disabled={loadingCopyPoolId === pool.id || members.length === 0}
                      onClick={() => void handleOpenCopyEmails(pool)}
                      title="按 Google 免费群组上限每批 10 个导出并一键复制本号池内全部 SA 邮箱"
                      className={btnGhostCls}
                    >
                      {loadingCopyPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Copy className="h-3.5 w-3.5 text-sky-600" />
                      )}
                      复制 SA 邮箱
                    </button>
                    <button
                      type="button"
                      disabled={testingPoolId === pool.id || members.length === 0}
                      onClick={() => void handleTestPool(pool.id)}
                      className={btnGhostCls}
                    >
                      {testingPoolId === pool.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Activity className="h-3.5 w-3.5 text-emerald-600" />
                      )}
                      批量测活
                    </button>
                    <button
                      type="button"
                      disabled={pool.account_ids.length === 0}
                      onClick={() => setAuditingPool(pool)}
                      className={btnGhostCls}
                      title="检测池内失效账号与悬空引用，支持预览后一键移出或清理"
                    >
                      <ShieldOff className="h-3.5 w-3.5 text-amber-600" />
                      清理无效号
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleResetPoolHealth(pool)}
                      className={btnGhostCls}
                    >
                      <RotateCcw className="h-3.5 w-3.5" /> 重置冷却
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setEditingPool({
                          id: pool.id,
                          name: pool.name,
                          description: pool.description,
                          account_ids: [...pool.account_ids],
                          strategy: pool.strategy,
                          cooldown_base_secs: pool.cooldown_base_secs,
                        })
                      }
                      className={btnGhostCls}
                    >
                      <Pencil className="h-3.5 w-3.5" /> 编辑
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setDeletingPool(pool);
                        setDeletePoolIncludeLocalSas(false);
                      }}
                      title="删除号池（可选同步删除本地 SA 或前往全链路云端清理）"
                      className={btnDangerCls}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                }
              >
                {selectableDrives.length > 0 && members.length > 0 && (
                  <div className="px-4 py-2.5 bg-slate-50/70 dark:bg-zinc-900/50 border-b border-slate-200/80 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[11px] font-medium text-slate-500 dark:text-zinc-400">
                        权限视图：
                      </span>
                      <select
                        value={activeRoleDriveId}
                        onChange={(e) =>
                          setSelectedRoleDriveByPool((prev) => ({
                            ...prev,
                            [pool.id]: e.target.value,
                          }))
                        }
                        className="rounded border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 py-0.5 text-[11px] text-slate-700 dark:text-zinc-200"
                      >
                        {selectableDrives.map((d) => (
                          <option key={d.drive_id} value={d.drive_id}>
                            {d.drive_name}
                          </option>
                        ))}
                      </select>
                      {roleMgr > 0 && (
                        <span className="rounded-full border border-purple-200 dark:border-purple-800/70 bg-purple-50 dark:bg-purple-950/50 px-2 py-0.5 text-[11px] font-medium text-purple-700 dark:text-purple-300">
                          管理员 {roleMgr}
                        </span>
                      )}
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                          roleCm > 0
                            ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50 dark:bg-emerald-950/50 text-emerald-700 dark:text-emerald-300'
                            : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-500 dark:text-zinc-400'
                        }`}
                      >
                        内容管理员 {roleCm}
                      </span>
                      {roleContrib > 0 && (
                        <span className="rounded-full border border-sky-200 dark:border-sky-800/70 bg-sky-50 dark:bg-sky-950/50 px-2 py-0.5 text-[11px] font-medium text-sky-700 dark:text-sky-300">
                          贡献者 {roleContrib}
                        </span>
                      )}
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[11px] font-medium ${
                          roleViewer > 0
                            ? 'border-indigo-200 dark:border-indigo-800/70 bg-indigo-50 dark:bg-indigo-950/50 text-indigo-700 dark:text-indigo-300'
                            : 'border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 text-slate-500 dark:text-zinc-400'
                        }`}
                      >
                        查看者 {roleViewer}
                      </span>
                      {roleNoAccess > 0 && (
                        <span className="rounded-full border border-red-200 dark:border-red-800/70 bg-red-50 dark:bg-red-950/50 px-2 py-0.5 text-[11px] font-medium text-red-700 dark:text-red-300">
                          无权限 {roleNoAccess}
                        </span>
                      )}
                      {roleUnknown > 0 && (
                        <span className="rounded-full border border-slate-200 dark:border-zinc-700 bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-[11px] text-slate-500 dark:text-zinc-400">
                          未检测 {roleUnknown}
                        </span>
                      )}
                    </div>
                    <div className="text-[11px]">
                      {writableUnlocked > 0 ? (
                        <span className="inline-flex items-center gap-1 text-emerald-700 dark:text-emerald-300 font-medium">
                          <Check className="h-3.5 w-3.5 shrink-0" />
                          <span>{writableUnlocked} 个可写账号就绪（支持拉树 / 拉元数据 / 云端去重与回传）</span>
                        </span>
                      ) : cloudWritableLocked > 0 ? (
                        <span className="inline-flex items-center gap-1 text-amber-700 dark:text-amber-300 font-medium">
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                          <span>有 {cloudWritableLocked} 个云端内容管理员，但均开启了本地只读锁（关闭只读锁即可写入/去重）</span>
                        </span>
                      ) : roleViewer > 0 && roleUnknown === 0 ? (
                        <span className="text-indigo-700 dark:text-indigo-300">
                          只读并发池（可并发拉树与拉元数据；如需云端去重请另配「内容管理员」SA）
                        </span>
                      ) : (
                        <span className="text-slate-500 dark:text-zinc-400">
                          点击右上角「检测网盘权限」识别各成员在「{activeRoleDrive?.drive_name || '目标盘'}」中的真实角色
                        </span>
                      )}
                    </div>
                  </div>
                )}

                {report && (
                  <div className="px-4 py-2.5 bg-slate-50/80 dark:bg-zinc-900/70 border-b border-slate-200/80 dark:border-zinc-800 space-y-1.5">
                    <div className="text-xs font-medium text-slate-700 dark:text-zinc-300">
                      最近测活结果：正常 {report.ok_count} / {report.total}
                    </div>
                    <div className="flex flex-wrap gap-2">
                      {report.results.map((r) => (
                        <span
                          key={r.account_id}
                          title={r.message}
                          className={`inline-flex items-center gap-1 rounded border px-2 py-0.5 text-[11px] ${
                            r.ok
                              ? 'border-emerald-200 dark:border-emerald-800/70 bg-emerald-50/60 dark:bg-emerald-950/30 text-emerald-700 dark:text-emerald-300'
                              : 'border-red-200 dark:border-red-800/70 bg-red-50/60 dark:bg-red-950/30 text-red-700 dark:text-red-300'
                          }`}
                        >
                          {r.ok ? (
                            <CheckCircle2 className="h-3 w-3" />
                          ) : (
                            <XCircle className="h-3 w-3" />
                          )}
                          <span>{r.name}</span>
                          <span className="font-mono opacity-75">{r.latency_ms}ms</span>
                        </span>
                      ))}
                    </div>
                  </div>
                )}

                <div className="overflow-x-auto">
                  <table className="w-full border-collapse">
                    <thead>
                      <tr>
                        <th className={tableThCls}>成员账号</th>
                        <th className={tableThCls}>类型 / QPS</th>
                        <th className={tableThCls}>
                          网盘角色{activeRoleDrive ? `（${activeRoleDrive.drive_name}）` : ''}
                        </th>
                        <th className={tableThCls}>健康状态</th>
                        <th className={tableThCls}>在飞 / 累计请求</th>
                        <th className={tableThCls}>错误 / 平均延迟</th>
                      </tr>
                    </thead>
                    <tbody>
                      {members.length === 0 ? (
                        <tr>
                          <td colSpan={6} className="py-8 text-center text-xs text-slate-400">
                            该号池尚未勾选成员账号，请点击「编辑」添加
                          </td>
                        </tr>
                      ) : (
                        members.map((m) => {
                          const h = healthMap.get(m.id);
                          const isSa = m.auth_type === 'service_account';
                          const roleRec = activeRoleDriveId
                            ? roleMap.get(`${m.id}::${activeRoleDriveId}`)
                            : undefined;
                          return (
                            <tr
                              key={m.id}
                              className="hover:bg-slate-50 dark:hover:bg-zinc-800/50 transition-colors"
                            >
                              <td className={tableTdCls}>
                                <div className="font-medium text-slate-800 dark:text-zinc-200">
                                  {m.name}
                                </div>
                                <div className="text-[11px] font-mono text-slate-400">
                                  {m.email || '-'}
                                </div>
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <div className="flex items-center gap-1.5">
                                  <span
                                    className={`rounded px-1.5 py-0.5 text-[11px] font-medium ${
                                      isSa
                                        ? 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
                                        : 'bg-slate-100 text-slate-600 dark:bg-zinc-800 dark:text-zinc-300'
                                    }`}
                                  >
                                    {isSa ? 'SA' : 'OAuth'}
                                  </span>
                                  <span className="font-mono text-xs text-slate-500">
                                    {m.qps_limit ? `${m.qps_limit} QPS` : '全局 QPS'}
                                  </span>
                                </div>
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <DriveRoleBadge
                                  role={roleRec}
                                  readOnlyLock={m.read_only_lock}
                                />
                              </td>
                              <td className={`${tableTdCls} whitespace-nowrap`}>
                                <HealthBadge health={h} />
                              </td>
                              <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                                <span className="text-blue-600 dark:text-blue-400 font-semibold">
                                  {h?.inflight ?? 0}
                                </span>{' '}
                                / {h?.total_requests ?? 0}
                              </td>
                              <td className={`${tableTdCls} font-mono text-xs whitespace-nowrap`}>
                                <span
                                  className={
                                    (h?.total_errors ?? 0) > 0
                                      ? 'text-red-600 dark:text-red-400 font-medium'
                                      : 'text-slate-500'
                                  }
                                >
                                  {h?.total_errors ?? 0} 错
                                </span>{' '}
                                · {h?.avg_latency_ms ?? 0}ms
                              </td>
                            </tr>
                          );
                        })
                      )}
                    </tbody>
                  </table>
                </div>
              </Panel>
            );
          })}
        </div>
      )}
    </>
  );
}
