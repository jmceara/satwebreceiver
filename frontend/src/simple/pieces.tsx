// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { SimpleIcon, type SimpleIconName } from './icons';

/** A coloured note: an icon, a sentence in bold, an explanation and sometimes a button. */
export function SimpleNote({
  tone,
  icon,
  title,
  children,
  action,
  alert = false,
}: {
  readonly tone: 'info' | 'ok' | 'warn' | 'bad';
  readonly icon: SimpleIconName;
  readonly title: string;
  readonly children?: ReactNode;
  readonly action?: ReactNode;
  /** The note answers something the person just did: it is announced. */
  readonly alert?: boolean | undefined;
}) {
  return (
    <div className={`sm-note sm-tone-${tone}`} role={alert ? 'alert' : undefined}>
      <SimpleIcon name={icon} />
      <div>
        <b>{title}</b>
        {children}
        {action !== undefined && <br />}
        {action}
      </div>
    </div>
  );
}

/** A switch as the mockup draws it: the words, the state in a word and the track. */
export function SimpleSwitch({
  label,
  help,
  state,
  on,
  disabled = false,
  onPress,
}: {
  readonly label: string;
  readonly help: string;
  readonly state: string;
  readonly on: boolean;
  readonly disabled?: boolean | undefined;
  readonly onPress: () => void;
}) {
  return (
    <button type="button" className="sm-switch" role="switch" aria-checked={on} disabled={disabled} onClick={onPress}>
      <span>
        <b>{label}</b>
        <span className="sm-muted">{help}</span>
      </span>
      <span className="sm-switch-state">{state}</span>
      <span className="sm-track" />
    </button>
  );
}

/** One of a few choices, side by side. */
export function SimplePill<T extends string>({
  label,
  value,
  options,
  onChoose,
}: {
  readonly label: string;
  readonly value: T;
  readonly options: readonly { readonly value: T; readonly text: string }[];
  readonly onChoose: (value: T) => void;
}) {
  return (
    <span className="sm-pill" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={option.value === value}
          onClick={() => {
            onChoose(option.value);
          }}
        >
          {option.text}
        </button>
      ))}
    </span>
  );
}
