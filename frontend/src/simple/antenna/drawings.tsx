// SPDX-License-Identifier: GPL-3.0-or-later

import type { Target } from './aim';

/** The drawings of the antenna screens, as the approved mockup draws them. All of them repeat in a picture what the words say. */

const RAD = Math.PI / 180;
/** North has the same letter in both languages. */
const NORTH = 'N';

/** The direction on a small compass. */
export function DirectionFigure({ azimuth }: { readonly azimuth: number }) {
  const x = 52 + 34 * Math.sin(azimuth * RAD);
  const y = 52 - 34 * Math.cos(azimuth * RAD);
  return (
    <svg className="sm-figure" viewBox="0 0 104 104" aria-hidden="true">
      <circle cx="52" cy="52" r="42" fill="none" stroke="var(--simple-line)" strokeWidth="2" />
      <text x="52" y="24" textAnchor="middle" fontSize="13" fontWeight="700" fill="currentColor">
        {NORTH}
      </text>
      <path d={`M52 52L${String(x)} ${String(y)}`} stroke="var(--acc-info)" strokeWidth="5" strokeLinecap="round" />
      <circle cx={x} cy={y} r="7" fill="var(--acc-info)" />
    </svg>
  );
}

/** The height, between the horizon and the top of the sky. */
export function HeightFigure({ elevation }: { readonly elevation: number }) {
  const x = 16 + 72 * Math.cos(elevation * RAD);
  const y = 88 - 72 * Math.sin(elevation * RAD);
  return (
    <svg className="sm-figure" viewBox="0 0 104 104" aria-hidden="true">
      <path d="M16 88H98M16 88V14" stroke="var(--simple-line)" strokeWidth="2" />
      <path d="M88 88A72 72 0 0 0 16 16" fill="none" stroke="var(--simple-line)" strokeWidth="2" strokeDasharray="4 5" />
      <path d={`M16 88L${String(x)} ${String(y)}`} stroke="var(--acc-info)" strokeWidth="5" strokeLinecap="round" />
      <circle cx={x} cy={y} r="7" fill="var(--acc-info)" />
    </svg>
  );
}

/** The antenna and its waves: as many as the signal is strong, or a cross. */
export function SignalFigure({ tone, waves, crossed }: { readonly tone: string; readonly waves: number; readonly crossed: boolean }) {
  return (
    <svg className={`sm-wave ${tone}`} viewBox="0 0 190 140" aria-hidden="true" fill="none" strokeLinecap="round" strokeWidth="9">
      <path d="M48 66A48 48 0 0 0 108 126Z" fill="currentColor" stroke="none" />
      <path d="M78 96L104 70" stroke="currentColor" strokeWidth="7" />
      <circle cx="106" cy="68" r="7" fill="currentColor" stroke="none" />
      {[22, 40, 58].map((r, index) => (
        <path
          key={r}
          d={`M${String(106 + r * 0.17)} ${String(68 - r * 0.98)}A${String(r)} ${String(r)} 0 0 1 ${String(106 + r * 0.98)} ${String(68 - r * 0.17)}`}
          stroke={index < waves ? 'currentColor' : 'var(--surface-3)'}
        />
      ))}
      {crossed && <path d="M122 14L158 50M158 14L122 50" stroke="currentColor" strokeWidth="7" />}
    </svg>
  );
}

/** The phone on the arm of the antenna. */
export function RestFigure() {
  return (
    <svg width="170" height="170" viewBox="0 0 170 170" aria-hidden="true" fill="none" strokeLinecap="round">
      <path d="M30 60A72 72 0 0 0 118 140Z" fill="#1B2130" stroke="#63A7DA" strokeWidth="4" />
      <path d="M74 100L122 52" stroke="#9BA3B7" strokeWidth="6" />
      <circle cx="125" cy="49" r="9" fill="#63A7DA" />
      <rect x="82" y="62" width="22" height="42" rx="5" transform="rotate(45 93 83)" fill="#E8EBF1" stroke="#0B0E14" strokeWidth="3" />
      <path d="M138 22a26 26 0 0 1 14 14M142 6a44 44 0 0 1 24 24" stroke="#3ECF8E" strokeWidth="5" />
      <path d="M68 142l-16 22h44" stroke="#9BA3B7" strokeWidth="5" />
    </svg>
  );
}

const onDial = (radius: number, degrees: number): readonly [string, string] => [
  (120 + radius * Math.sin(degrees * RAD)).toFixed(1),
  (120 - radius * Math.cos(degrees * RAD)).toFixed(1),
];

/** The compass that turns with the phone: the white tip is the phone, the green dot is the satellite. */
export function CompassDial({ target, turn, right, points }: { readonly target: Target; readonly turn: number; readonly right: boolean; readonly points: string }) {
  const heading = target.azimuth + turn;
  const goal = onDial(104, -turn);
  return (
    <svg viewBox="-10 -10 260 260" aria-hidden="true">
      <circle cx="120" cy="120" r="104" fill="#0F141E" stroke="#3a465c" strokeWidth="2" />
      {Array.from({ length: 72 }, (_, index) => (
        <path
          key={index}
          d={`M${onDial(104, index * 5 - heading).join(',')}L${onDial(index % 6 ? 98 : 92, index * 5 - heading).join(',')}`}
          stroke="#6D7890"
          strokeWidth={index % 6 ? 1 : 2}
        />
      ))}
      {Array.from(points).map((letter, index) => {
        const [x, y] = onDial(78, index * 90 - heading);
        return (
          <text key={index} x={x} y={Number(y) + 7} textAnchor="middle" fontSize="20" fontWeight="700" fill={index === 0 ? '#F68C99' : '#B7BFD0'}>
            {letter}
          </text>
        );
      })}
      {!right && <path d={`M${onDial(104, 0).join(',')}A104 104 0 0 ${turn < 0 ? '1' : '0'} ${goal.join(',')}`} stroke="#F0B22C" strokeWidth="9" fill="none" />}
      <circle cx={goal[0]} cy={goal[1]} r="13" fill="#3ECF8E" stroke="#05070B" strokeWidth="4" />
      <path d="M120 34L133 66H107Z" fill="#fff" />
      <path d="M120 66V150" stroke="#fff" strokeWidth="4" strokeLinecap="round" />
      <circle cx="120" cy="120" r="7" fill="#fff" />
    </svg>
  );
}

const onArc = (radius: number, degrees: number): readonly [string, string] => [
  (30 + radius * Math.cos(degrees * RAD)).toFixed(1),
  (190 - radius * Math.sin(degrees * RAD)).toFixed(1),
];

/** The height seen from the side: the white arm is the phone, the green dot is the satellite. */
export function TiltDrawing({ target, lift, horizon, top }: { readonly target: Target; readonly lift: number; readonly horizon: string; readonly top: string }) {
  const now = target.elevation + lift;
  const goal = onArc(160, target.elevation);
  return (
    <svg viewBox="0 0 230 210" aria-hidden="true">
      <path d={`M${onArc(160, 0).join(',')}A160 160 0 0 0 ${onArc(160, 90).join(',')}`} stroke="#3a465c" strokeWidth="3" fill="none" />
      <path d="M20 190H215" stroke="#6D7890" strokeWidth="2" />
      <text x="212" y="207" textAnchor="end" fontSize="12" fontWeight="600" fill="#B7BFD0">
        {horizon}
      </text>
      <text x="42" y="24" fontSize="12" fontWeight="600" fill="#B7BFD0">
        {top}
      </text>
      <path d={`M${onArc(160, now).join(',')}A160 160 0 0 ${lift < 0 ? '0' : '1'} ${goal.join(',')}`} stroke="#F0B22C" strokeWidth="10" fill="none" />
      <path d={`M30 190L${onArc(150, target.elevation).join(',')}`} stroke="#3ECF8E" strokeWidth="3" strokeDasharray="7 7" />
      <circle cx={goal[0]} cy={goal[1]} r="11" fill="#3ECF8E" stroke="#05070B" strokeWidth="4" />
      <path d={`M30 190L${onArc(132, now).join(',')}`} stroke="#fff" strokeWidth="7" strokeLinecap="round" />
      <circle cx="30" cy="190" r="8" fill="#fff" />
    </svg>
  );
}
