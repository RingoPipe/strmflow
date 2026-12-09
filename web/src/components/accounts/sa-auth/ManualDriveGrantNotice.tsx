import { Users } from 'lucide-react';

export function ManualDriveGrantNotice() {
  return (
    <div className="rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/50 px-3 py-2 text-xs text-slate-600 dark:text-zinc-400 flex items-center gap-2">
      <Users className="h-4 w-4 text-indigo-500 shrink-0" />
      当前未填写共享盘管理员账号：StrmFlow
      将跳过自动操作共享盘权限，执行完成后你只需把群组邮箱手动添加到目标共享盘即可。
    </div>
  );
}
