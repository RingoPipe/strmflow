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
import type { AccountPool } from '../../../types/accounts';
import { RowActionMenu, type RowActionItem } from '../../ui/PrecisionPrimitives';
import { btnGhostCls } from '../../ui/styles';
import { buildEditingPoolDraft } from './poolListHelpers';
import type { EditingPoolDraft } from '../../accounts/modals/PoolEditorModal';

interface PoolCardActionsProps {
  pool: AccountPool;
  memberCount: number;
  drivesCount: number;
  probingRoles: boolean;
  loadingCopy: boolean;
  testing: boolean;
  resettingHealth?: boolean;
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
  resettingHealth = false,
  onProbeRoles,
  onOpenAuthModal,
  onOpenCopyEmails,
  onTestPool,
  onAuditPool,
  onResetHealth,
  onEditPool,
  onDeletePool,
}: PoolCardActionsProps) {
  const menuItems: RowActionItem[] = [
    {
      key: 'auth',
      label: '授权与清理',
      icon: <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />,
      disabled: memberCount === 0,
      onSelect: () => onOpenAuthModal(pool, 'grant'),
    },
    {
      key: 'copy',
      label: loadingCopy ? '加载 SA 邮箱中...' : '复制 SA 邮箱',
      icon: loadingCopy ? (
        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
      ) : (
        <Copy className="h-3.5 w-3.5" aria-hidden="true" />
      ),
      disabled: loadingCopy || memberCount === 0,
      onSelect: () => {
        void onOpenCopyEmails(pool);
      },
    },
    {
      key: 'audit',
      label: '清理无效号',
      icon: <ShieldOff className="h-3.5 w-3.5" aria-hidden="true" />,
      disabled: pool.account_ids.length === 0,
      onSelect: () => onAuditPool(pool),
    },
    {
      key: 'reset',
      label: resettingHealth ? '重置冷却中...' : '重置冷却',
      icon: resettingHealth ? (
        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
      ) : (
        <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
      ),
      disabled: resettingHealth,
      onSelect: () => {
        void onResetHealth(pool);
      },
    },
    {
      key: 'edit',
      label: '编辑号池',
      icon: <Pencil className="h-3.5 w-3.5" aria-hidden="true" />,
      separatorBefore: true,
      onSelect: () => onEditPool(buildEditingPoolDraft(pool)),
    },
    {
      key: 'delete',
      label: '删除号池',
      icon: <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />,
      danger: true,
      onSelect: () => onDeletePool(pool),
    },
  ];

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <button
        type="button"
        disabled={probingRoles || memberCount === 0 || drivesCount === 0}
        aria-busy={probingRoles || undefined}
        onClick={() => void onProbeRoles(pool)}
        title="实时查询成员在绑定网盘中的角色"
        className={btnGhostCls}
      >
        {probingRoles ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        ) : (
          <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
        )}
        检测网盘权限
      </button>
      <button
        type="button"
        disabled={testing || memberCount === 0}
        aria-busy={testing || undefined}
        onClick={() => void onTestPool(pool.id)}
        className={btnGhostCls}
      >
        {testing ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        ) : (
          <Activity className="h-3.5 w-3.5" aria-hidden="true" />
        )}
        批量测活
      </button>
      <RowActionMenu ariaLabel={`更多号池操作：${pool.name}`} items={menuItems} />
    </div>
  );
}
