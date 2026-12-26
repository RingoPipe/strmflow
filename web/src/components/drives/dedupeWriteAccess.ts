import type { AccountDriveRole, AccountPool, GoogleAccount } from '../../types/accounts';
import type { DriveRecord } from '../../types/drives';

interface PoolWriteSummary {
  writableReady: number;
  contentMgrs: number;
  viewers: number;
  total: number;
}

export function resolveDedupeWriteAccess({
  dupDriveId,
  dupDrv,
  writePoolId,
  accounts,
  pools,
  accountDriveRoles,
}: {
  dupDriveId: string;
  dupDrv?: DriveRecord;
  writePoolId?: string;
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountDriveRoles: AccountDriveRole[];
}) {
  const accountsById = new Map<string, GoogleAccount>();
  for (const acc of accounts) {
    if (!accountsById.has(acc.id)) {
      accountsById.set(acc.id, acc);
    }
  }

  const poolsById = new Map<string, AccountPool>();
  for (const pool of pools) {
    if (!poolsById.has(pool.id)) {
      poolsById.set(pool.id, pool);
    }
  }

  const roleByAccountId = new Map<string, AccountDriveRole>();
  for (const role of accountDriveRoles) {
    if (role.drive_id === dupDriveId && !roleByAccountId.has(role.account_id)) {
      roleByAccountId.set(role.account_id, role);
    }
  }

  const primaryAcc = dupDrv ? accountsById.get(dupDrv.account_id) : undefined;

  const isAccWritable = (acc?: GoogleAccount, role?: AccountDriveRole) => {
    if (!acc || acc.enabled === false || acc.read_only_lock) return false;
    if (role && role.role !== 'error') return role.can_trash_move;
    return true;
  };

  const poolSummaryCache = new Map<string, PoolWriteSummary>();

  const summarizePool = (pool: AccountPool): PoolWriteSummary => {
    const cached = poolSummaryCache.get(pool.id);
    if (cached) return cached;

    let writableReady = 0;
    let contentMgrs = 0;
    let viewers = 0;
    const accountIds = Array.isArray(pool.account_ids) ? pool.account_ids : [];
    for (const aid of accountIds) {
      const acc = accountsById.get(aid);
      const r = roleByAccountId.get(aid);
      if (isAccWritable(acc, r)) writableReady++;
      if (r && (r.role === 'manager' || r.role === 'content_manager')) contentMgrs++;
      else if (r && (r.role === 'viewer' || r.role === 'commenter')) viewers++;
    }
    const summary: PoolWriteSummary = {
      writableReady,
      contentMgrs,
      viewers,
      total: accountIds.length,
    };
    poolSummaryCache.set(pool.id, summary);
    return summary;
  };

  const chosenWritePool = writePoolId ? poolsById.get(writePoolId) : undefined;
  const boundPool = dupDrv?.pool_id ? poolsById.get(dupDrv.pool_id) : undefined;

  let effectiveWritableCount = 0;
  let writeSourceDesc = '';
  if (chosenWritePool) {
    const s = summarizePool(chosenWritePool);
    effectiveWritableCount = s.writableReady;
    writeSourceDesc = `指定号池「${chosenWritePool.name}」：${s.writableReady} 个可写账号（内容管理员 ${s.contentMgrs} / 查看者 ${s.viewers}）`;
  } else {
    const boundSum = boundPool ? summarizePool(boundPool) : null;
    if (boundPool && boundSum && boundSum.writableReady > 0) {
      effectiveWritableCount = boundSum.writableReady;
      writeSourceDesc = `自动使用绑定号池「${boundPool.name}」内的 ${boundSum.writableReady} 个可写账号`;
    } else if (
      isAccWritable(primaryAcc, primaryAcc ? roleByAccountId.get(primaryAcc.id) : undefined)
    ) {
      effectiveWritableCount = 1;
      writeSourceDesc = `自动回落网盘主账号「${primaryAcc?.name || dupDrv?.account_id || ''}」（单可写号）`;
    } else {
      effectiveWritableCount = 0;
      writeSourceDesc = primaryAcc?.read_only_lock
        ? `主账号「${primaryAcc.name}」已开只读锁，且绑定号池内无可用内容管理员`
        : '当前所选通道无可用内容管理员/读写账号';
    }
  }

  return {
    effectiveWritableCount,
    writeSourceDesc,
    dedupeWriteBlocked: effectiveWritableCount === 0,
    summarizePool,
  };
}
