// SPDX-License-Identifier: GPL-3.0-or-later

/** The ornament of the public page: a planet and its orbit. */
export function OrbitMark() {
  return (
    <svg className="pg-orbit-mark" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="4.2" />
      <ellipse cx="12" cy="12" rx="10" ry="4.2" transform="rotate(-28 12 12)" />
    </svg>
  );
}
