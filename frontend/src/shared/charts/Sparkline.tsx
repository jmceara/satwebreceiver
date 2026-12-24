// SPDX-License-Identifier: GPL-3.0-or-later

import { sparklineShape } from './historyModel';

const WIDTH = 120;
const HEIGHT = 40;

/**
 * The small line under the value of a card: inline SVG of the project, a path drawn from real points only. A gap
 * (`null`) ends the line; a lone step is a dot; a constant series is a straight line. With nothing to draw the
 * caller shows its own empty state, not this component. `label` is the text alternative.
 */
export function Sparkline({
  values,
  label,
  tone,
}: {
  readonly values: readonly (number | null)[];
  /** Already translated: what the line shows. */
  readonly label: string;
  /** `warning` or `error` colour the line only where the monitor defines a threshold. */
  readonly tone?: 'warning' | 'error' | undefined;
}) {
  const shape = sparklineShape(values, WIDTH, HEIGHT, 2, 0);
  if (shape === null) return null;
  return (
    <svg
      className="sparkline"
      data-tone={tone}
      viewBox={`0 0 ${String(WIDTH)} ${String(HEIGHT)}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={label}
      focusable="false"
    >
      {shape.paths.map((path) => {
        const start = path.slice(1, path.indexOf(' '));
        const end = path.slice(path.lastIndexOf('L') + 1, path.lastIndexOf(' '));
        return <path key={`area-${path}`} d={`${path} L${end} ${String(HEIGHT)} L${start} ${String(HEIGHT)}Z`} className="sparkline-area" />;
      })}
      {shape.paths.map((path) => (
        <path key={path} d={path} className="sparkline-line" vectorEffect="non-scaling-stroke" />
      ))}
      {shape.dots.map((dot) => (
        <path key={`${String(dot.x)}-${String(dot.y)}`} d={`M${String(dot.x)} ${String(dot.y)}h0.01`} className="sparkline-dot" vectorEffect="non-scaling-stroke" />
      ))}
    </svg>
  );
}
