// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronDown, ChevronRight, CircleAlert } from 'lucide-react';
import { useEffect, useId, useState } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { useI18n } from '../../i18n/useI18n';
import { useMediaQuery } from '../../layout/useMediaQuery';
import { ChoiceList } from '../../modules/configuration/ChoiceList';
import { fieldMode, shownIn, useInterfaceMode, type InterfaceMode } from '../interfaceMode';
import type { GroupNavigation, SettingField, SettingsBlock, SettingsGroup, SettingValue } from './types';

/** The mode of a field: its own, or the registry's. */
export function modeOf(field: SettingField): InterfaceMode {
  return field.mode ?? fieldMode(field.key);
}

/** A field whose only choice is fixed by the driver is a fact, not a control. */
function isFixed(field: SettingField): boolean {
  return field.control.type === 'choice' && field.control.choices.length === 1;
}

/** Below this width the group list of *item-page* becomes a choice above the fields (docs/frontend/layout-styles.md). */
const GROUP_LIST_QUERY = '(max-width: 640px)';

type Draft = boolean | string;

/** A set is held as its values in order, as text, so an edit that comes back to the stored set is no change. */
const toDraft = (value: SettingValue): Draft =>
  typeof value === 'boolean' ? value : typeof value === 'object' ? JSON.stringify([...value].sort()) : String(value);

/** The values of a set held as a draft. */
function setOf(draft: Draft): readonly string[] {
  if (typeof draft !== 'string') return [];
  try {
    const parsed: unknown = JSON.parse(draft);
    return Array.isArray(parsed) ? parsed.filter((item): item is string => typeof item === 'string') : [];
  } catch {
    return [];
  }
}

/** The value a draft stands for, or `null` when a number cannot be read. */
function fromDraft(field: SettingField, draft: Draft): SettingValue | null {
  if (field.control.type === 'choices') return setOf(draft);
  if (field.control.type === 'number') {
    // A decimal comma (pt-BR) reads as a point.
    const text = String(draft).trim().replace(',', '.');
    if (text === '') return null;
    const number = Number(text);
    return Number.isFinite(number) ? number : null;
  }
  return draft;
}

/** The first problem of the server for this field: by registry key or by option name, any path. */
function problemOf(details: Readonly<Record<string, Readonly<Record<string, string>>>>, field: SettingField): string | undefined {
  const own = details[field.option] ?? details[field.key];
  if (own === undefined) return undefined;
  return own[''] ?? Object.values(own)[0];
}

/** The stored values of the fields of the groups, by option name. */
function storedValues(groups: readonly SettingsGroup[]): (option: string) => SettingValue | undefined {
  const values = new Map(groups.flatMap((group) => group.fields.map((field) => [field.option, field.value] as const)));
  return (option) => values.get(option);
}

/** Whether the condition of a field holds for the values the block has now. */
function conditionHolds(field: SettingField, valueOf: (option: string) => SettingValue | undefined): boolean {
  const condition = field.shownWhen;
  if (condition === undefined) return true;
  if (typeof condition === 'function') return condition(valueOf);
  const current = valueOf(condition.option);
  return current !== undefined && condition.values.some((value) => String(value) === String(current));
}

/**
 * The visible part of the groups in a mode: in the Simple mode an advanced field is not drawn unless
 * the server found a problem in it, and a group with no field left is not listed. A field whose
 * condition does not hold (`shownWhen`) is not drawn and not counted.
 */
export function visibleGroups(
  groups: readonly SettingsGroup[],
  mode: InterfaceMode,
  hasProblem: (field: SettingField) => boolean = () => false,
  valueOf: (option: string) => SettingValue | undefined = storedValues(groups),
): { readonly groups: readonly SettingsGroup[]; readonly hidden: number } {
  let hidden = 0;
  const shown: SettingsGroup[] = [];
  for (const group of groups) {
    const fields = group.fields.filter((field) => {
      if (!conditionHolds(field, valueOf)) return false;
      const visible = shownIn(mode, modeOf(field)) || hasProblem(field);
      if (!visible) hidden += 1;
      return visible;
    });
    if (fields.length > 0) shown.push({ ...group, fields });
  }
  return { groups: shown, hidden };
}

interface SettingRowProps {
  readonly field: SettingField;
  readonly draft: Draft;
  readonly error: string | undefined;
  readonly showKey: boolean;
  readonly onChange: (draft: Draft) => void;
}

/** One field: label, the option key in the Advanced mode, the control, one sentence of help, the problem. */
function SettingRow({ field, draft, error, showKey, onChange }: SettingRowProps) {
  const { t } = useI18n();
  const id = useId();
  const helpId = `${id}-help`;
  const errorId = `${id}-error`;
  const keyId = `${id}-key`;
  const describedBy =
    [showKey && keyId, field.help !== undefined && helpId, error !== undefined && errorId].filter(Boolean).join(' ') ||
    undefined;
  const key = showKey ? (
    <code className="detail-setting-key" id={keyId}>
      {field.key}
    </code>
  ) : null;
  const problem =
    error === undefined ? null : (
      <p className="field-error" id={errorId}>
        <Icon icon={CircleAlert} />
        {error}
      </p>
    );

  if (isFixed(field) && field.control.type === 'choice') {
    const only = field.control.choices[0];
    return (
      <div className="detail-setting detail-setting-fixed">
        <span className="detail-setting-label">{field.label}</span>
        {key}
        <span className="detail-setting-value">{only?.label}</span>
        {field.help !== undefined && <p className="field-help">{field.help}</p>}
        {problem}
      </div>
    );
  }

  if (field.control.type === 'choices') {
    const control = field.control;
    const labelId = `${id}-label`;
    return (
      <div
        className={error === undefined ? 'detail-setting field' : 'detail-setting field has-error'}
        data-option={field.key}
        role="group"
        aria-labelledby={labelId}
        aria-describedby={describedBy}
      >
        <span className="field-label" id={labelId}>
          {field.label}
        </span>
        {key}
        <ChoiceList
          groups={control.groups}
          selected={setOf(draft)}
          allLabel={control.allLabel}
          emptyText={control.emptyText}
          onChange={(selected) => {
            onChange(JSON.stringify([...selected].sort()));
          }}
        />
        {field.help !== undefined && (
          <p className="field-help" id={helpId}>
            {field.help}
          </p>
        )}
        {problem}
      </div>
    );
  }

  if (field.control.type === 'switch') {
    return (
      <div className="detail-setting" data-option={field.key}>
        <Switch
          label={field.label}
          help={field.help}
          checked={draft === true}
          aria-invalid={error !== undefined ? true : undefined}
          onChange={(event) => {
            onChange(event.currentTarget.checked);
          }}
        />
        {key}
        {problem}
      </div>
    );
  }

  const control = field.control;
  const common = {
    id,
    'aria-describedby': describedBy,
    'aria-invalid': error !== undefined ? (true as const) : undefined,
  };
  return (
    <div className={error === undefined ? 'detail-setting field' : 'detail-setting field has-error'} data-option={field.key}>
      <label className="field-label" htmlFor={id}>
        {field.label}
      </label>
      {key}
      {control.type === 'choice' ? (
        <Select
          {...common}
          value={String(draft)}
          onChange={(event) => {
            onChange(event.currentTarget.value);
          }}
        >
          {control.choices.map((choice) => (
            <option key={choice.value} value={choice.value}>
              {choice.label}
            </option>
          ))}
        </Select>
      ) : control.type === 'number' ? (
        <span className="detail-setting-number">
          <Input
            {...common}
            className="mono"
            inputMode="decimal"
            value={String(draft)}
            min={control.min}
            max={control.max}
            step={control.step}
            onChange={(event) => {
              onChange(event.currentTarget.value);
            }}
          />
          {control.unit !== undefined && <span className="detail-setting-unit">{control.unit}</span>}
        </span>
      ) : control.lines !== undefined ? (
        <Textarea
          {...common}
          className="mono"
          rows={control.lines}
          value={String(draft)}
          maxLength={control.maxLength}
          onChange={(event) => {
            onChange(event.currentTarget.value);
          }}
        />
      ) : (
        <Input
          {...common}
          value={String(draft)}
          maxLength={control.maxLength}
          onChange={(event) => {
            onChange(event.currentTarget.value);
          }}
        />
      )}
      {field.help !== undefined && (
        <p className="field-help" id={helpId}>
          {field.help}
        </p>
      )}
      {problem}
      {field.control.type === 'number' && error === undefined && fromDraft(field, draft) === null && (
        <p className="field-error">
          <Icon icon={CircleAlert} />
          {t('collection.notANumber')}
        </p>
      )}
    </div>
  );
}

interface SettingsBodyProps {
  readonly block: SettingsBlock;
  readonly navigation: GroupNavigation;
  /** Called when the section gains or loses unsaved edits; the shells ask before leaving with edits. */
  readonly onDirtyChange?: ((dirty: boolean) => void) | undefined;
}

/**
 * A Settings section: its groups navigated as the style asks, the fields the interface mode shows,
 * the hidden count line and the save bar. *Save* sends this item alone through the per-item save of
 * ADR-035 and puts the server's problems on the fields; *Discard* drops the edits.
 */
export function SettingsBody({ block, navigation, onDirtyChange }: SettingsBodyProps) {
  const { t } = useI18n();
  const { mode } = useInterfaceMode();
  const narrow = useMediaQuery(GROUP_LIST_QUERY);
  const groupChoiceId = useId();
  const [drafts, setDrafts] = useState<Readonly<Record<string, Draft>>>({});
  /** Values saved here and not yet sent back by the screen. */
  const [committed, setCommitted] = useState<Readonly<Record<string, SettingValue>>>({});
  const [details, setDetails] = useState<Readonly<Record<string, Readonly<Record<string, string>>>>>({});
  const [message, setMessage] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const fields = block.groups.flatMap((group) => group.fields);
  const stored = (field: SettingField): SettingValue => committed[field.option] ?? field.value;
  const changed = fields.filter((field) => {
    const draft = drafts[field.option];
    return draft !== undefined && draft !== toDraft(stored(field));
  });
  const dirty = changed.length > 0;

  useEffect(() => {
    onDirtyChange?.(dirty);
  }, [dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange?.(false), [onDirtyChange]);

  const byOption = new Map(fields.map((field) => [field.option, field] as const));
  /** The value a field holds now: its draft when it can be read, else what is stored. */
  const currentOf = (option: string): SettingValue | undefined => {
    const field = byOption.get(option);
    if (field === undefined) return undefined;
    const draft = drafts[option];
    return draft === undefined ? stored(field) : (fromDraft(field, draft) ?? undefined);
  };
  /** The problem the field's own check finds in its edited value. */
  const checkOf = (field: SettingField): string | undefined => {
    if (field.check === undefined || drafts[field.option] === undefined) return undefined;
    const value = currentOf(field.option);
    return value === undefined ? undefined : field.check(value);
  };
  const { groups, hidden } = visibleGroups(block.groups, mode, (field) => problemOf(details, field) !== undefined, currentOf);
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set(groups[0] === undefined ? [] : [groups[0].id]));
  const [chosen, setChosen] = useState<string | null>(null);

  const edit = (field: SettingField, draft: Draft) => {
    setDrafts((current) => ({ ...current, [field.option]: draft }));
  };
  const discard = () => {
    setDrafts({});
    setDetails({});
    setMessage(null);
  };
  const shownNow = new Set(groups.flatMap((group) => group.fields.map((field) => field.option)));
  const unreadable = changed.some(
    (field) => fromDraft(field, drafts[field.option] ?? '') === null || (shownNow.has(field.option) && checkOf(field) !== undefined),
  );
  const save = async () => {
    const changes: Record<string, SettingValue> = {};
    for (const field of changed) {
      const value = fromDraft(field, drafts[field.option] ?? '');
      if (value === null) return;
      changes[field.option] = value;
    }
    setSaving(true);
    setMessage(null);
    try {
      const result = await block.save(changes);
      if (result.cancelled) return;
      if (result.ok) {
        setCommitted((current) => ({ ...current, ...changes }));
        setDrafts({});
        setDetails({});
        return;
      }
      setDetails(result.details);
      setMessage(result.message);
    } finally {
      setSaving(false);
    }
  };

  const showKey = mode === 'advanced';
  const rows = (group: SettingsGroup) =>
    group.fields.map((field) => (
      <SettingRow
        key={field.option}
        field={field}
        draft={drafts[field.option] ?? toDraft(stored(field))}
        error={problemOf(details, field) ?? checkOf(field)}
        showKey={showKey}
        onChange={(draft) => {
          edit(field, draft);
        }}
      />
    ));

  let body;
  if (navigation.type === 'single') {
    const group = groups.find((candidate) => candidate.id === navigation.group);
    const Title = navigation.headingLevel === 2 ? 'h2' : 'h3';
    body = group === undefined ? null : (
      <section className="detail-group" aria-label={group.label}>
        <Title className="detail-group-title">{group.label}</Title>
        {rows(group)}
      </section>
    );
  } else if (navigation.type === 'rows') {
    body = (
      <ul className="levels-list" aria-label={t('collection.groups')}>
        {groups.map((group) => (
          <li key={group.id}>
            <button
              type="button"
              className="levels-row"
              onClick={() => {
                navigation.onOpen(group.id);
              }}
            >
              <span className="levels-row-text">
                <span className="levels-row-name">{group.label}</span>
                <span className="levels-row-summary">{t('collection.settingsCount', { count: group.fields.length })}</span>
              </span>
              <Icon icon={ChevronRight} />
            </button>
          </li>
        ))}
      </ul>
    );
  } else if (navigation.type === 'list') {
    const current = groups.find((group) => group.id === chosen) ?? groups[0];
    const hiddenLine = hidden > 0 && <p className="detail-hidden-count">{t('collection.hiddenSettings', { count: hidden })}</p>;
    body = (
      <div className="detail-group-split">
        {narrow ? (
          <div className="detail-group-choice field">
            <label className="field-label" htmlFor={groupChoiceId}>
              {t('collection.group')}
            </label>
            <Select
              id={groupChoiceId}
              value={current?.id ?? ''}
              onChange={(event) => {
                setChosen(event.currentTarget.value);
              }}
            >
              {groups.map((group) => (
                <option key={group.id} value={group.id}>
                  {group.label} · {t('collection.settingsCount', { count: group.fields.length })}
                </option>
              ))}
            </Select>
            {hiddenLine}
          </div>
        ) : (
          <div className="detail-group-side">
            <nav className="detail-group-list" aria-label={t('collection.groups')}>
              {groups.map((group) => (
                <button
                  key={group.id}
                  type="button"
                  className="detail-group-pick"
                  aria-current={group.id === current?.id ? 'true' : undefined}
                  onClick={() => {
                    setChosen(group.id);
                  }}
                >
                  <span className="detail-group-pick-name">{group.label}</span>
                  <span className="detail-group-pick-count">{t('collection.settingsCount', { count: group.fields.length })}</span>
                </button>
              ))}
            </nav>
            {hiddenLine}
          </div>
        )}
        {current !== undefined && (
          <section className="detail-group" aria-label={current.label}>
            <h3 className="detail-group-title">{current.label}</h3>
            {rows(current)}
          </section>
        )}
      </div>
    );
  } else {
    body = groups.map((group) => {
      const expanded = open.has(group.id) || group.fields.some((field) => problemOf(details, field) !== undefined);
      const panelId = `detail-group-${group.id}`;
      return (
        <section key={group.id} className="detail-group">
          <h3 className="detail-group-title">
            <button
              type="button"
              className="detail-group-toggle"
              aria-expanded={expanded}
              aria-controls={panelId}
              onClick={() => {
                setOpen((current) => {
                  const next = new Set(current);
                  if (next.has(group.id)) next.delete(group.id);
                  else next.add(group.id);
                  return next;
                });
              }}
            >
              <Icon icon={expanded ? ChevronDown : ChevronRight} />
              {group.label}
            </button>
          </h3>
          <div id={panelId} hidden={!expanded}>
            {rows(group)}
          </div>
        </section>
      );
    });
  }

  return (
    <div className="detail-settings">
      {body}
      {hidden > 0 && navigation.type !== 'list' && <p className="detail-hidden-count">{t('collection.hiddenSettings', { count: hidden })}</p>}
      {message !== null && (
        <Alert tone="error" title={t('collection.saveRefused')}>
          {message}
        </Alert>
      )}
      {/* Level 2 of *levels* lists the groups; the bar shows there only while edits wait, so they are never stranded. */}
      {(navigation.type !== 'rows' || dirty) && (
        <div className="detail-save-bar" role="group" aria-label={t('collection.saveBar')}>
          <span className="detail-save-state" aria-live="polite">
            {dirty ? t('collection.unsaved', { count: changed.length }) : t('collection.noUnsaved')}
          </span>
          <Button variant="ghost" disabled={!dirty || saving} onClick={discard}>
            {t('collection.discard')}
          </Button>
          <Button
            variant="primary"
            disabled={!dirty || saving || unreadable}
            onClick={() => {
              void save();
            }}
          >
            {saving ? t('collection.saving') : t('collection.save')}
          </Button>
        </div>
      )}
    </div>
  );
}
