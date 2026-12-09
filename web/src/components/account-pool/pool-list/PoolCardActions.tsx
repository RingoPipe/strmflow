import {
  Activity,
  Copy,
  KeyRound,
  Loader2,
  Pencil,
  RotateCcw,
  ShieldCheck,
  ShieldOff,
  Trash2,
} from 'lucide-react';
import type { AccountPool } from '../../../types';
import { btnDangerCls, btnGhostCls } from '../../UiPrimitives';
import { buildEditingPoolDraft } from './poolListHelpers';
import type { EditingPoolDraft } from '../../accounts/modals/PoolEditorModal';

export interface PoolCardActionsProps {
  pool: AccountPool;
  memberCount: number;
  drivesCount: number;
  probingRoles: boolean;
  loadingCopy: boolean;
  testing: boolean;
  onProbeRoles: (pool: AccountPool) => Promise<void>;
  onOpenAuthModal: (pool: AccountPool, initialTab?: 'grant' | 'cleanup') => void;
  onOpenCopyEmails: (pool: AccountPool) => Promise<void>;
  onTestPool: (poolId: string) => Promise<void>;
  onAuditPool: (pool: AccountPool) => void;
  onResetHealth: (pool: AccountPool) => Promise<void>;
  onEditPool: (draft: EditingPoolDraft) => void;
  onDeletePool: (pool: AccountPool) => void;
}

export function PoolCardActions({
  pool,
  memberCount,
  drivesCount,
  probingRoles,
  loadingCopy,
  testing,
  onProbeRoles,
  onOpenAuthModal,
  onOpenCopyEmails,
  onTestPool,
  onAuditPool,
  onResetHealth,
  onEditPool,
  onDeletePool,
}: PoolCardActionsProps) {
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <button
        type="button"
        disabled={probingRoles || memberCount === 0 || drivesCount === 0}
        onClick={() => void onProbeRoles(pool)}
        title="实时向 Google Drive API 查询每个成员在绑定网盘中的角色（管理员 / 内容管理员 / 贡献者 / 查看者 / 无权限）"
        className={btnGhostCls}
      >
        {probingRoles ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <ShieldCheck className="h-3.5 w-3.5 text-indigo-600" />
        )}
        检测网盘权限
      </button>
      <button
        type="button"
        disabled={memberCount === 0}
        onClick={() => onOpenAuthModal(pool, 'grant')}
        title="对该号池执行 3 模式批量授权，或打开全链路安全清理（收回共享盘权限 / 清理域名群组 / 删除 GCP 云端 SA / 清理本地记录）"
        className={btnGhostCls}
      >
        <KeyRound className="h-3.5 w-3.5 text-purple-600" />
        授权与清理
      </button>
      <button
        type="button"
        disabled={loadingCopy || memberCount === 0}
        onClick={() => void onOpenCopyEmails(pool)}
        title="按 Google 免费群组上限每批 10 个导出并一键复制本号池内全部 SA 邮箱"
        className={btnGhostCls}
      >
        {loadingCopy ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <Copy className="h-3.5 w-3.5 text-sky-600" />
        )}
        复制 SA 邮箱
      </button>
      <button
        type="button"
        disabled={testing || memberCount === 0}
        onClick={() => void onTestPool(pool.id)}
        className={btnGhostCls}
      >
        {testing ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <Activity className="h-3.5 w-3.5 text-emerald-600" />
        )}
        批量测活
      </button>
      <button
        type="button"
        disabled={pool.account_ids.length === 0}
        onClick={() => onAuditPool(pool)}
        className={btnGhostCls}
        title="检测池内失效账号与悬空引用，支持预览后一键移出或清理"
      >
        <ShieldOff className="h-3.5 w-3.5 text-amber-600" />
        清理无效号
      </button>
      <button type="button" onClick={() => void onResetHealth(pool)} className={btnGhostCls}>
        <RotateCcw className="h-3.5 w-3.5" /> 重置冷却
      </button>
      <button
        type="button"
        onClick={() => onEditPool(buildEditingPoolDraft(pool))}
        className={btnGhostCls}
      >
        <Pencil className="h-3.5 w-3.5" /> 编辑
      </button>
      <button
        type="button"
        onClick={() => onDeletePool(pool)}
        title="删除号池（可选同步删除本地 SA 或前往全链路云端清理）"
        className={btnDangerCls}
      >
        <Trash2 className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
