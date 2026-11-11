// SPDX-License-Identifier: GPL-3.0-or-later

import type { LucideIcon } from 'lucide-react';
import { useRef, type KeyboardEvent } from 'react';

import { Icon } from './Icon';

export interface TabItem {
  readonly id: string;
  readonly label: string;
  readonly icon?: LucideIcon | undefined;
}

interface TabsProps {
  /** Accessible name of the tab list, already translated. */
  readonly label: string;
  /** Prefix that links tabs and panels (`tabId` and `panelId`). */
  readonly idPrefix: string;
  readonly items: readonly TabItem[];
  readonly selected: string;
  readonly onSelect: (id: string) => void;
}

export const tabId = (prefix: string, id: string) => `${prefix}-tab-${id}`;
export const panelId = (prefix: string, id: string) => `${prefix}-panel-${id}`;

/** Tab list with roving focus: arrows, Home and End move and select; Tab leaves the list. */
export function Tabs({ label, idPrefix, items, selected, onSelect }: TabsProps) {
  const refs = useRef(new Map<string, HTMLButtonElement>());

  function move(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    const count = items.length;
    let next: number;
    switch (event.key) {
      case 'ArrowRight':
        next = (index + 1) % count;
        break;
      case 'ArrowLeft':
        next = (index - 1 + count) % count;
        break;
      case 'Home':
        next = 0;
        break;
      case 'End':
        next = count - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = items[next];
    if (target === undefined) return;
    onSelect(target.id);
    refs.current.get(target.id)?.focus();
  }

  return (
    <div className="tabs" role="tablist" aria-label={label}>
      {items.map((item, index) => (
        <button
          key={item.id}
          ref={(element) => {
            if (element === null) refs.current.delete(item.id);
            else refs.current.set(item.id, element);
          }}
          type="button"
          role="tab"
          className="tab"
          id={tabId(idPrefix, item.id)}
          aria-selected={item.id === selected}
          aria-controls={panelId(idPrefix, item.id)}
          tabIndex={item.id === selected ? 0 : -1}
          onClick={() => {
            onSelect(item.id);
          }}
          onKeyDown={(event) => {
            move(event, index);
          }}
        >
          {item.icon !== undefined && <Icon icon={item.icon} />}
          {item.label}
        </button>
      ))}
    </div>
  );
}
