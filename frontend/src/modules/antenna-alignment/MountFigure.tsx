// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';
import type { MountEdge } from './phoneSensors';

/** Where the arrow leaves the phone seen from above, and the way it points, for each edge. */
const ARROWS: Readonly<Record<MountEdge, { readonly from: readonly [number, number]; readonly to: readonly [number, number]; readonly edge: readonly [number, number, number, number] }>> = {
  // The phone of the top view spans x 200..250 and y 30..130; the camera is at the top.
  top: { from: [225, 30], to: [225, 6], edge: [204, 30, 246, 30] },
  bottom: { from: [225, 130], to: [225, 148], edge: [204, 130, 246, 130] },
  left: { from: [200, 80], to: [170, 80], edge: [200, 36, 200, 124] },
  right: { from: [250, 80], to: [282, 80], edge: [250, 36, 250, 124] },
};

/**
 * How the phone lies on the antenna for the chosen edge (owner review 2026-11-21): on the left the
 * dish seen from the side, with the phone flat on its feed arm along the boresight; on the right
 * the phone seen from above, the chosen edge drawn thick with an arrow toward the satellite. The
 * same facts are written in the text of the figure, so the drawing is never the only key.
 */
export function MountFigure({ edge }: { readonly edge: MountEdge }) {
  const { t } = useI18n();
  const arrow = ARROWS[edge];
  const edgeName = t(`antennaAlignment.phone.calibration.edges.${edge}`);
  return (
    <figure className="mount-figure" data-testid="phone-mount-figure" data-edge={edge}>
      <svg viewBox="0 0 300 160" role="img" aria-label={t('antennaAlignment.phone.calibration.figure.alt', { edge: edgeName })} focusable="false">
        <defs>
          <marker id="mount-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse">
            <path d="M0 0 L10 5 L0 10 Z" className="mount-arrow-head" />
          </marker>
        </defs>
        {/* Side view: ground, mast, dish, feed arm with the phone on it, boresight to the satellite. */}
        <line className="mount-ground" x1="6" y1="150" x2="150" y2="150" />
        <line className="mount-mast" x1="46" y1="150" x2="46" y2="110" />
        <path className="mount-dish" d="M 20 72 Q 34 118 86 118" />
        <line className="mount-arm" x1="46" y1="104" x2="100" y2="67" />
        <rect className="mount-phone-side" x="59" y="81" width="28" height="5" rx="1.5" transform="rotate(-34 73 83.5)" />
        <line className="mount-boresight" x1="46" y1="104" x2="134" y2="44" markerEnd="url(#mount-arrow)" />
        <g className="mount-satellite" transform="translate(140 26)">
          <rect x="-4" y="-4" width="8" height="8" />
          <rect x="-16" y="-2" width="10" height="4" />
          <rect x="6" y="-2" width="10" height="4" />
        </g>
        <text className="mount-caption" x="78" y="12" textAnchor="middle">
          {t('antennaAlignment.phone.calibration.figure.side')}
        </text>
        {/* Top view of the phone: camera at the top, the chosen edge thick, the arrow toward the satellite. */}
        <rect className="mount-phone" x="200" y="30" width="50" height="100" rx="7" />
        <rect className="mount-screen" x="205" y="40" width="40" height="80" rx="2" />
        <circle className="mount-camera" cx="225" cy="35" r="2" />
        <line className="mount-edge" x1={arrow.edge[0]} y1={arrow.edge[1]} x2={arrow.edge[2]} y2={arrow.edge[3]} />
        <line className="mount-direction" x1={arrow.from[0]} y1={arrow.from[1]} x2={arrow.to[0]} y2={arrow.to[1]} markerEnd="url(#mount-arrow)" />
      </svg>
      <figcaption className="field-note">{t('antennaAlignment.phone.calibration.figure.caption', { edge: edgeName })}</figcaption>
    </figure>
  );
}
