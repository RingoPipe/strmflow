export type DeliveryDotState = 'ok' | 'fail' | 'idle';

export interface DeliveryDotMatrixProps {
  states: DeliveryDotState[];
  label?: string;
}

export function DeliveryDotMatrix({ states, label }: DeliveryDotMatrixProps) {
  const okCount = states.filter((st) => st === 'ok').length;
  const failCount = states.filter((st) => st === 'fail').length;
  const idleCount = states.filter((st) => st === 'idle').length;
  const summary = `正常 ${okCount}，异常 ${failCount}，空闲 ${idleCount}`;
  const accessibleLabel = label ? `${label}：${summary}` : `投递状态：${summary}`;

  return (
    <span
      title={accessibleLabel}
      role="img"
      aria-label={accessibleLabel}
      className="inline-flex items-center gap-1.5"
      data-testid="delivery-dot-matrix"
    >
      {states.map((st, idx) => (
        <span
          key={idx}
          aria-hidden="true"
          data-state={st}
          className={
            st === 'ok'
              ? 'h-2 w-2 rounded-full bg-indicator-good shrink-0'
              : st === 'fail'
                ? 'h-2 w-2 rotate-45 rounded-[1px] bg-indicator-bad shrink-0'
                : 'h-2 w-2 rounded-full border-[1.5px] border-indicator-neutral bg-transparent shrink-0'
          }
        />
      ))}
    </span>
  );
}
