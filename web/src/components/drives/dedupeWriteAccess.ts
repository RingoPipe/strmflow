import type {
  AccountDriveRole,
  AccountPool,
  DriveRecord,
  GoogleAccount,
} from '../../types';

export interface PoolWriteSummary {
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
  const primaryAcc = dupDrv
    ? accounts.find((a) => a.id === dupDrv.account_id)
    : undefined;
  const roleKey = (aid: string) =>
    accountDriveRoles.find((r) => r.account_id === aid && r.drive_id === dupDriveId);

  const isAccWritable = (acc?: GoogleAccount) => {
    if (!acc || acc.enabled === false || acc.read_only_lock) return false;
    const r = roleKey(acc.id);
    if (r && r.role !== 'error') return r.can_trash_move;
    return true;
  };

  const summarizePool = (pool: AccountPool): PoolWriteSummary => {
    let writableReady = 0;
    let contentMgrs = 0;
    let viewers = 0;
    for (const aid of pool.account_ids) {
      const acc = accounts.find((a) => a.id === aid);
      const r = roleKey(aid);
      if (isAccWritable(acc)) writableReady++;
      if (r && (r.role === 'manager' || r.role === 'content_manager')) contentMgrs++;
      else if (r && (r.role === 'viewer' || r.role === 'commenter')) viewers++;
    }
    return { writableReady, contentMgrs, viewers, total: pool.account_ids.length };
  };

  const chosenWritePool = writePoolId
    ? pools.find((p) => p.id === writePoolId)
    : undefined;
  const boundPool = dupDrv?.pool_id
    ? pools.find((p) => p.id === dupDrv.pool_id)
    : undefined;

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
    } else if (isAccWritable(primaryAcc)) {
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
