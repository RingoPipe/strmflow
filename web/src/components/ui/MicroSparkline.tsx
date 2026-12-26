export interface MicroSparklineProps {
  values: number[];
  active?: boolean;
  label?: string;
}

export function MicroSparkline({ values, active = true, label }: MicroSparklineProps) {
  const width = 54;
  const height = 18;
  const finiteValues = values.filter(Number.isFinite);
  if (!active || finiteValues.length < 2) {
    return (
      <svg
        width={width}
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        role={label ? 'img' : undefined}
        aria-label={label}
        aria-hidden={label ? undefined : true}
        className="shrink-0 overflow-visible"
      >
        <line
          x1={1}
          y1={11}
          x2={width - 1}
          y2={11}
          strokeWidth={1.2}
          strokeDasharray="2 3"
          className="stroke-border-strong opacity-75"
        />
      </svg>
    );
  }

  const maxVal = Math.max(...finiteValues, 1);
  const minVal = Math.min(...finiteValues, 0);
  const span = Math.max(maxVal - minVal, 1);
  const stepX = (width - 4) / (finiteValues.length - 1);
  const pts = finiteValues.map((v, idx) => ({
    x: Number((2 + idx * stepX).toFixed(2)),
    y: Number((height - 3 - ((v - minVal) / span) * (height - 6)).toFixed(2)),
  }));

  let d = `M ${pts[0].x} ${pts[0].y}`;
  for (let i = 1; i < pts.length; i += 1) {
    const prev = pts[i - 1];
    const curr = pts[i];
    const cx = Number(((prev.x + curr.x) / 2).toFixed(2));
    d += ` C ${cx} ${prev.y}, ${cx} ${curr.y}, ${curr.x} ${curr.y}`;
  }
  const last = pts[pts.length - 1];

  return (
    <svg
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className="shrink-0 overflow-visible"
    >
      <path
        d={d}
        fill="none"
        strokeWidth={1.45}
        strokeLinecap="round"
        strokeLinejoin="round"
        className="stroke-emerald-600/85 dark:stroke-emerald-400/85"
      />
      <circle cx={last.x} cy={last.y} r={2} className="fill-emerald-600 dark:fill-emerald-400" />
    </svg>
  );
}
