// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert, ExternalLink } from 'lucide-react';
import { useCallback, useId, useMemo } from 'react';

import type { ApiClient } from '../../api/client';
import { PUBLIC_PAGE_PATH, parseSelector, selectorOf } from '../../api/publicGallery';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { cx } from '../../components/cx';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { GroupToggle } from './GroupToggle';
import type { EntriesJson } from './sdrEntry';

/** Without `getProductFacets` no received channel is offered (the selectors already saved stay listed). */
export type PublicGalleryApi = Partial<Pick<ApiClient, 'getProductFacets'>>;

/** `images.publicGallery` as the page holds it (task 274). */
export interface PublicGallerySetting {
  readonly enabled: boolean;
  readonly title: string;
  readonly products: readonly string[];
  readonly maxAgeDays: number;
  readonly showStationLocation: boolean;
}

export const DEFAULT_PUBLIC_GALLERY: PublicGallerySetting = {
  enabled: false,
  title: '',
  products: [],
  maxAgeDays: 7,
  showStationLocation: false,
};

const MAX_TITLE_CHARS = 80;

function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

/** The setting in the `images` section of the settings, with the defaults for what is missing. */
export function publicGalleryOf(images: Record<string, unknown>): PublicGallerySetting {
  const value = record(images['publicGallery']);
  const products = Array.isArray(value['products'])
    ? value['products'].filter((item): item is string => typeof item === 'string')
    : [];
  return {
    enabled: value['enabled'] === true,
    title: typeof value['title'] === 'string' ? value['title'] : '',
    products,
    maxAgeDays: typeof value['maxAgeDays'] === 'number' ? value['maxAgeDays'] : DEFAULT_PUBLIC_GALLERY.maxAgeDays,
    showStationLocation: value['showStationLocation'] === true,
  };
}

interface Choice {
  readonly selector: string;
  readonly label: string;
}

/** A whole number of days from 1 to 365; `null` otherwise. */
function days(text: string): number | null {
  if (!/^\d{1,3}$/.test(text.trim())) return null;
  const value = Number(text.trim());
  return value >= 1 && value <= 365 ? value : null;
}

interface PublicGalleryPanelProps {
  readonly api: PublicGalleryApi;
  /** The whole settings document the page holds (the rules of the enhanced products are read from it). */
  readonly settings: Record<string, unknown>;
  /** The draft of `images.publicGallery` the Images form holds; the page's Save stores it (task 390). */
  readonly value: EntriesJson;
  readonly onChange: (value: EntriesJson) => void;
  /** The problem of the field, from reading it or from the server. */
  readonly error?: string | undefined;
  /** The problems of the server by the member of the setting they are about (`products`, `products[3]`). */
  readonly details?: Readonly<Record<string, string>> | undefined;
}

/**
 * The public gallery of task 274 (ADR-036), in Configuration → Images: on or off, the products a visitor sees (the
 * rules of the automatic enhanced products and the received channels), the title, the age window and the approximate
 * station position. It edits `images.publicGallery` inside the form, which saves it with the rest of the page; it holds
 * only view state (the received channels offered).
 */
export function PublicGalleryPanel({ api, settings, value, onChange, error, details = {} }: PublicGalleryPanelProps) {
  const { t } = useI18n();
  const headingId = useId();
  const images = record(settings['images']);
  const current = publicGalleryOf({ publicGallery: value });
  const enabled = current.enabled;
  const title = current.title;
  // The days are held as typed, so a half-typed number is not lost; the form reads them when it saves.
  const daysText = typeof value['maxAgeDays'] === 'string' ? value['maxAgeDays'] : String(current.maxAgeDays);
  const showLocation = current.showStationLocation;
  const chosen = current.products;
  const patch = (changes: Record<string, unknown>) => {
    onChange({ ...value, ...changes });
  };

  const loadFacets = useCallback(
    (signal: AbortSignal) => api.getProductFacets?.({ media: 'image' }, { signal }) ?? Promise.resolve(null),
    [api],
  );
  const facets = useRequest(loadFacets);

  const rules = useMemo<readonly Choice[]>(() => {
    const configured = record(images['enhancementRules']);
    const found = new Map<string, Choice>();
    for (const [id, value] of Object.entries(configured)) {
      const rule = record(value);
      const name = typeof rule['name'] === 'string' && rule['name'] !== '' ? rule['name'] : id;
      found.set(id, { selector: selectorOf('rule', id), label: rule['enabled'] === false ? t('publicGalleryAdmin.ruleOff', { name }) : name });
    }
    for (const value of facets.data?.rule?.values ?? []) {
      if (!found.has(value.value)) found.set(value.value, { selector: selectorOf('rule', value.value), label: value.value });
    }
    return [...found.values()].sort((a, b) => a.label.localeCompare(b.label));
  }, [images, facets.data, t]);

  // The animations are made by the rules that ask for them (`animationFrames` of 2 or more); each rule is a choice.
  const animations = useMemo<readonly Choice[]>(() => {
    const configured = record(images['enhancementRules']);
    const found = new Map<string, Choice>();
    for (const [id, value] of Object.entries(configured)) {
      const rule = record(value);
      const frames = typeof rule['animationFrames'] === 'number' ? rule['animationFrames'] : 0;
      if (frames < 2) continue;
      const name = typeof rule['name'] === 'string' && rule['name'] !== '' ? rule['name'] : id;
      found.set(id, { selector: selectorOf('animation', id), label: t('publicGalleryAdmin.animationOf', { name }) });
    }
    return [...found.values()].sort((a, b) => a.label.localeCompare(b.label));
  }, [images, t]);

  const channels = useMemo<readonly Choice[]>(
    () =>
      (facets.data?.channel.values ?? [])
        .map((value) => ({
          selector: selectorOf('channel', value.value),
          label: t('publicGalleryAdmin.channel', { channel: value.value }),
        }))
        .sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true })),
    [facets.data, t],
  );

  const known = new Set([...rules, ...channels, ...animations].map((choice) => choice.selector));
  const others: readonly Choice[] = chosen
    .filter((selector) => !known.has(selector))
    .map((selector) => ({ selector, label: parseSelector(selector)?.value ?? selector }));

  const toggle = (selector: string, on: boolean) => {
    patch({ products: on ? (chosen.includes(selector) ? chosen : [...chosen, selector]) : chosen.filter((item) => item !== selector) });
  };

  /** Chooses every selector of a group, or clears the group; the selectors of the other groups stay. */
  const setGroup = (choices: readonly Choice[], on: boolean) => {
    const selectors = new Set(choices.map((choice) => choice.selector));
    const rest = chosen.filter((selector) => !selectors.has(selector));
    patch({ products: on ? [...rest, ...choices.map((choice) => choice.selector)] : rest });
  };

  const maxAgeDays = days(daysText);
  const daysProblem = maxAgeDays === null ? t('publicGalleryAdmin.daysInvalid') : details['maxAgeDays'];
  const productsProblem = Object.entries(details).find(([member]) => /^products(\[\d+\])?$/.test(member))?.[1];
  // What is about none of the members drawn with their own problem is said at the top, never on another field.
  const otherProblem = maxAgeDays !== null && [daysProblem, productsProblem, details['title']].every((text) => text === undefined) ? error : undefined;
  const pageAddress = `${window.location.origin}${PUBLIC_PAGE_PATH}`;

  const group = (legend: string, choices: readonly Choice[], empty: string | null) => (
    <fieldset className="kind-list public-gallery-products">
      <legend className="field-label">{legend}</legend>
      <GroupToggle
        groupName={legend}
        total={choices.length}
        chosen={choices.filter((choice) => chosen.includes(choice.selector)).length}
        onSet={(on) => {
          setGroup(choices, on);
        }}
      />
      {choices.length === 0 && empty !== null && <p className="field-help">{empty}</p>}
      {choices.map((choice) => (
        <label key={choice.selector} className="kind-option">
          <input
            type="checkbox"
            checked={chosen.includes(choice.selector)}
            onChange={(event) => {
              toggle(choice.selector, event.target.checked);
            }}
          />
          <span>{choice.label}</span>
        </label>
      ))}
    </fieldset>
  );

  return (
    <section className="public-gallery-panel" aria-labelledby={headingId}>
      <h3 id={headingId}>{t('publicGalleryAdmin.title')}</h3>
      <p className="field-help">{t('publicGalleryAdmin.intro')}</p>
      {otherProblem !== undefined && <Alert tone="error">{otherProblem}</Alert>}
      <FormGrid>
        <div className="field field-full">
          <Switch
            label={t('publicGalleryAdmin.enabled')}
            help={t('publicGalleryAdmin.enabledHelp')}
            checked={enabled}
            onChange={(event) => {
              patch({ enabled: event.target.checked });
            }}
          />
        </div>
        <div className="field field-full public-gallery-address">
          <span className="field-label">{t('publicGalleryAdmin.address')}</span>
          <code>{pageAddress}</code>
          <a className="button button-secondary" href={PUBLIC_PAGE_PATH} target="_blank" rel="noopener noreferrer">
            <Icon icon={ExternalLink} />
            {t('publicGalleryAdmin.open')}
          </a>
        </div>
        <Field label={t('publicGalleryAdmin.galleryTitle')} help={t('publicGalleryAdmin.galleryTitleHelp')} error={details['title']}>
          {(control) => (
            <Input
              {...control}
              value={title}
              maxLength={MAX_TITLE_CHARS}
              onChange={(event) => {
                patch({ title: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('publicGalleryAdmin.maxAgeDays')}
          help={t('publicGalleryAdmin.maxAgeDaysHelp')}
          error={daysProblem}
        >
          {(control) => (
            <Input
              {...control}
              inputMode="numeric"
              value={daysText}
              onChange={(event) => {
                patch({ maxAgeDays: event.target.value });
              }}
            />
          )}
        </Field>
        <div className="field field-full">
          <Switch
            label={t('publicGalleryAdmin.showLocation')}
            help={t('publicGalleryAdmin.showLocationHelp')}
            checked={showLocation}
            onChange={(event) => {
              patch({ showStationLocation: event.target.checked });
            }}
          />
        </div>
        <div className={cx('field', 'field-full', productsProblem !== undefined && 'has-error')}>
          <span className="field-label">{t('publicGalleryAdmin.products')}</span>
          <p className="field-help">{t('publicGalleryAdmin.productsHelp')}</p>
          {productsProblem !== undefined && (
            <p className="field-error">
              <Icon icon={CircleAlert} />
              {productsProblem}
            </p>
          )}
          <div className="public-gallery-groups">
            {group(t('publicGalleryAdmin.rules'), rules, t('publicGalleryAdmin.noRules'))}
            {group(t('publicGalleryAdmin.channels'), channels, facets.status === 'loading' ? null : t('publicGalleryAdmin.noChannels'))}
            {group(t('publicGalleryAdmin.animations'), animations, t('publicGalleryAdmin.noAnimations'))}
            {others.length > 0 && group(t('publicGalleryAdmin.others'), others, null)}
          </div>
        </div>
      </FormGrid>
      {enabled && chosen.length === 0 && <Alert tone="attention">{t('publicGalleryAdmin.nothingChosen')}</Alert>}
      <p className="field-help">{t('publicGalleryAdmin.proxyNote')}</p>
    </section>
  );
}
