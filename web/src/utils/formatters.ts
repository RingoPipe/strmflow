export function formatNodeScale(nodes: number): string {
  if (nodes >= 10_000) {
    return `${(nodes / 10_000).toFixed(1)} 万`;
  }
  return nodes.toLocaleString();
}
