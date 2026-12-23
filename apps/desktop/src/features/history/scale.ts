const UNIT = 1024;

export interface SizeAxis {
  min: number;
  max: number;
  /** Where the grid lines are. */
  ticks: number[];
  /** The unit that all labels share: their numbers are round in no other one. */
  unit: number;
}

/**
 * The size axis of the timeline. It does not have to start at 0, or weeks of growth on a full disk
 * would be a flat line. But it always spans at least a fifth of the largest size, so that a change of
 * 1% takes at most a twentieth of the height and does not look like a leap. The ends are round
 * numbers in the unit of `formatBytes`, and never below 0.
 */
export function sizeAxis(sizes: number[]): SizeAxis {
  const lowest = Math.min(...sizes);
  const highest = Math.max(...sizes);
  const span = Math.max((highest - lowest) * 1.2, highest / 5, 1);
  const bottom = Math.max(0, (lowest + highest - span) / 2);

  let unit = 1;
  while (bottom + span >= unit * UNIT) unit *= UNIT;
  const step = Math.max(1, roundStep(span / 3 / unit) * unit);

  const min = Math.floor(bottom / step) * step;
  const max = Math.ceil((bottom + span) / step) * step;
  const ticks = [];
  for (let tick = min; tick <= max + step / 2; tick += step) ticks.push(tick);
  return { min, max, ticks, unit };
}

/** The next of 1, 2 and 5 times a power of ten. A tenth is the finest that `formatBytes` shows. */
function roundStep(rough: number): number {
  for (let power = 0.1; ; power *= 10) {
    for (const factor of [1, 2, 5]) {
      if (factor * power >= rough) return factor * power;
    }
  }
}
