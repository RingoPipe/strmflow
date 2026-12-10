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
        title="实时查询成员在绑定网盘中的角色"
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
        title="批量授权或执行全链路安全清理"
        className={btnGhostCls}
      >
        <KeyRound className="h-3.5 w-3.5 text-purple-600" />
        授权与清理
      </button>
      <button
        type="button"
        disabled={loadingCopy || memberCount === 0}
        onClick={() => void onOpenCopyEmails(pool)}
        title="按每批 10 个导出并复制 SA 邮箱"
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
        title="检测失效账号与悬空引用并清理"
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
        title="删除号池或前往云端清理"
        className={btnDangerCls}
      >
        <Trash2 className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
