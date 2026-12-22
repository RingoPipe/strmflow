interface PoolLocalCleanupStageProps {
  deleteLocalSas: boolean;
  deletePool: boolean;
  onDeleteLocalSasChange: (checked: boolean) => void;
  onDeletePoolChange: (checked: boolean) => void;
  onResetReport: () => void;
}

export function PoolLocalCleanupStage({
  deleteLocalSas,
  deletePool,
  onDeleteLocalSasChange,
  onDeletePoolChange,
  onResetReport,
}: PoolLocalCleanupStageProps) {
  return (
    <div className="flex flex-wrap gap-4 text-xs">
      <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
        <input
          type="checkbox"
          checked={deleteLocalSas}
          onChange={(e) => {
            onDeleteLocalSasChange(e.target.checked);
            onResetReport();
          }}
        />
        删除 StrmFlow 本地 SA 记录（自动跳过被其他号池或网盘主账号引用的 SA）
      </label>
      <label className="inline-flex items-center gap-2 cursor-pointer text-slate-700 dark:text-zinc-300">
        <input
          type="checkbox"
          checked={deletePool}
          onChange={(e) => {
            onDeletePoolChange(e.target.checked);
            onResetReport();
          }}
        />
        同步删除本号池分组（关联网盘自动解绑，不影响网盘本身）
      </label>
    </div>
  );
}
