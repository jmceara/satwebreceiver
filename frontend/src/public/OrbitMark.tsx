// SPDX-License-Identifier: GPL-3.0-or-later

/** The mark of the public page: a planet, its orbit and, in the large form, the satellite on it. */
export function OrbitMark({ satellite = false }: { readonly satellite?: boolean }) {
  return (
    <svg className="pg-orbit-mark" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={satellite ? 1.8 : 2} strokeLinecap="round" aria-hidden="true">
      <circle cx="12" cy="12" r="4.2" />
      <ellipse cx="12" cy="12" rx="10" ry="4.2" transform="rotate(-28 12 12)" />
      {satellite && <circle cx="20.2" cy="7.6" r="1.4" fill="currentColor" stroke="none" />}
    </svg>
  );
}
