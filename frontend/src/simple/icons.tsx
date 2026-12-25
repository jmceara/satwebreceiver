// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { cx } from '../components/cx';

/** The drawings of the approved mockup (docs/frontend/mockups/simple-mode.html), on a grid of 24. */
const DRAWINGS = {
  check: <path d="M5 12.5l4.5 4.5L19 7.5" />,
  checkCircle: <><circle cx="12" cy="12" r="9" /><path d="M8 12.4l2.8 2.8L16 9.6" /></>,
  no: <><circle cx="12" cy="12" r="9" /><path d="M5.8 5.8l12.4 12.4" /></>,
  warning: <><path d="M12 4L2.8 20h18.4z" /><path d="M12 10v4.5M12 17.4v.1" /></>,
  info: <><circle cx="12" cy="12" r="9" /><path d="M12 11v5.5M12 7.6v.1" /></>,
  close: <path d="M6 6l12 12M18 6L6 18" />,
  back: <path d="M15 5l-7 7 7 7" />,
  go: <path d="M9 5l7 7-7 7" />,
  right: <><path d="M4 15a8 8 0 0 1 14.5-3.5" /><path d="M19.5 5.5v6.5H13" /></>,
  left: <><path d="M20 15A8 8 0 0 0 5.5 11.5" /><path d="M4.5 5.5v6.5H11" /></>,
  up: <path d="M12 20V4M5.5 10.5L12 4l6.5 6.5" />,
  down: <path d="M12 4v16M5.5 13.5L12 20l6.5-6.5" />,
  play: <path d="M7 4.5l12 7.5-12 7.5z" />,
  pause: <path d="M8 5v14M16 5v14" />,
  download: <path d="M12 4v11M7 10.5l5 5 5-5M4.5 20h15" />,
  share: <path d="M12 15V4M8 7.5L12 3.5l4 4M6 11H5v9.5h14V11h-1" />,
  full: <path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5" />,
  sun: <><circle cx="12" cy="12" r="4"  /><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4" /></>,
  working: <path d="M12 3a9 9 0 1 0 9 9" />,
  phone: <><rect x="6.5" y="2.5" width="11" height="19" rx="2.5" /><path d="M11 18.500h2" /></>,
  images: <><rect x="3" y="4" width="18" height="16" rx="3" /><circle cx="9" cy="10" r="1.8" /><path d="M4 18l5.5-4.5L13 16l3-2.5 4.5 4" /></>,
  antenna: <><path d="M4.5 9.5a8 8 0 0 0 10 10z" /><path d="M9.5 14.5L14 10M8 18l-2 3h8" /><circle cx="14.6" cy="9.4" r="1.2" /><path d="M15 4a5 5 0 0 1 5 5" /></>,
  settings: <><path d="M4 7h9M19 7h1M4 17h1M11 17h9" /><circle cx="16" cy="7" r="2.6" /><circle cx="8" cy="17" r="2.6" /></>,
  pin: <><path d="M12 21.5s7-6.6 7-12a7 7 0 0 0-14 0c0 5.4 7 12 7 12z" /><circle cx="12" cy="9.5" r="2.6" /></>,
  locate: <><circle cx="12" cy="12" r="6" /><circle cx="12" cy="12" r="1.5" /><path d="M12 2.5V6M12 18v3.5M2.5 12H6M18 12h3.5" /></>,
  find: <><circle cx="11" cy="11" r="6.5" /><path d="M16 16l4.5 4.5" /></>,
  usb: <><rect x="7" y="8" width="10" height="13" rx="2" /><path d="M9.5 8V3h5v5M12 12v4" /></>,
  bolt: <path d="M13 3L5 13.5h6L10.5 21 19 10h-6z" />,
  satellite: <><rect x="9" y="9" width="6" height="6" rx="1" transform="rotate(45 12 12)" /><path d="M8 8L4 4M5.5 9.5l4-4M16 16l4 4M14.5 18.5l4-4M6 14a5 5 0 0 0 4 4" /></>,
  moon: <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5z" />,
  waiting: <circle cx="12" cy="12" r="9" strokeDasharray="2.5 3.5" />,
  disk: <><rect x="3" y="5" width="18" height="14" rx="3" /><path d="M3 14h18M16.5 16.6h.1" /></>,
  mark: <><path d="M4 20h16M6 16l1-4L16.500 2.500l3 3L10 15z" /></>,
  language: <><circle cx="12" cy="12" r="9" /><path d="M3 12h18M12 3c5 5.500 5 12.500 0 18M12 3c-5 5.500-5 12.500 0 18" /></>,
  leave: <><path d="M10 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4" /><path d="M15 8l4 4-4 4M19 12H9.5" /></>,
  advanced: <><path d="M4 6h16M4 12h16M4 18h10" /><circle cx="18" cy="18" r="1" /></>,
  signalNone: <><path d="M5 19v-2M10 19v-5M15 19V10M20 19V5" opacity=".35" /><path d="M4 4l16 16" /></>,
  signalWeak: <><path d="M5 19v-2M10 19v-5" /><path d="M15 19V10M20 19V5" opacity=".3" /></>,
  signalGood: <path d="M5 19v-2M10 19v-5M15 19V10M20 19V5" />,
} satisfies Record<string, ReactNode>;

export type SimpleIconName = keyof typeof DRAWINGS;

export function SimpleIcon({ name, className }: { readonly name: SimpleIconName; readonly className?: string | undefined }) {
  return (
    <svg className={cx('sm-ic', className)} viewBox="0 0 24 24" aria-hidden="true">
      {DRAWINGS[name]}
    </svg>
  );
}

/** The mark of the program, as the header of the mockup draws it (the drawing of `public/icons`). */
export function SimpleLogo() {
  return (
    <svg className="sm-logo" viewBox="0 0 512 512" aria-hidden="true">
      <rect width="512" height="512" fill="#0B0E14" />
      <g transform="rotate(-35 236 290)">
        <path d="M136 290A100 100 0 0 0 336 290Z" fill="#63A7DA" />
        <path d="M236 290V224" stroke="#9CCBEE" strokeWidth="12" />
        <circle cx="236" cy="212" r="15" fill="#3ECF8E" />
      </g>
      <path d="M236 372V418M188 418H284" stroke="#63A7DA" strokeWidth="18" strokeLinecap="round" />
      <g stroke="#3ECF8E" strokeWidth="16" strokeLinecap="round" fill="none">
        <path d="M318 142A58 58 0 0 1 372 196" />
        <path d="M326 98A104 104 0 0 1 416 188" />
      </g>
    </svg>
  );
}
