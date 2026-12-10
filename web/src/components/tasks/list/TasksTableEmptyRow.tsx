export function TasksTableEmptyRow() {
  return (
    <tr>
      <td colSpan={6} className="py-12 text-center text-xs text-ink-muted">
        暂无匹配的同步任务
      </td>
    </tr>
  );
}
