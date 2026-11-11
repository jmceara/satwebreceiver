// SPDX-License-Identifier: GPL-3.0-or-later

interface SectionNavItem {
  readonly id: string;
  readonly label: string;
}

interface SectionNavProps {
  /** Accessible name of the navigation, already translated. */
  readonly label: string;
  readonly items: readonly SectionNavItem[];
  readonly current: string;
  readonly onSelect: (id: string) => void;
}

/** Stacked menu of the sections of a screen (for example Configuration). */
export function SectionNav({ label, items, current, onSelect }: SectionNavProps) {
  return (
    <nav className="section-nav" aria-label={label}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          className="section-nav-item"
          aria-current={item.id === current ? 'true' : undefined}
          onClick={() => {
            onSelect(item.id);
          }}
        >
          {item.label}
        </button>
      ))}
    </nav>
  );
}
