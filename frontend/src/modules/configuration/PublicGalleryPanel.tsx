// SPDX-License-Identifier: GPL-3.0-or-later

import { ExternalLink } from 'lucide-react';
import { useCallback, useId, useMemo, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { PUBLIC_PAGE_PATH, parseSelector, selectorOf } from '../../api/publicGallery';
import type { ConfigSaved } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Switch } from '../../components/Switch';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';

/** Without `getProductFacets` no received channel is offered (the selectors already saved stay listed). */
export type PublicGalleryApi = Pick<ApiClient, 'saveConfigSection'> & Partial<Pick<ApiClient, 'getProductFacets'>>;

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
  /** The whole settings document the page holds. */
  readonly settings: Record<string, unknown>;
  readonly revision: string;
  /** The images section was saved: the page keeps the new document. */
  readonly onSaved: (result: ConfigSaved, images: Record<string, unknown>) => void;
  readonly onConflict: () => void;
}

/**
 * The public gallery of task 274 (ADR-036), in Configuration → Images and in both interface modes: on or off, the
 * products a visitor sees (the rules of the automatic enhanced products and the received channels), the title, the age
 * window and the approximate station position. It saves the `images` section with only `publicGallery` changed.
 */
export function PublicGalleryPanel({ api, settings, revision, onSaved, onConflict }: PublicGalleryPanelProps) {
  const { t } = useI18n();
  const toasts = useToast();
  const headingId = useId();
  const images = record(settings['images']);
  const current = publicGalleryOf(images);
  const [enabled, setEnabled] = useState(current.enabled);
  const [title, setTitle] = useState(current.title);
  const [daysText, setDaysText] = useState(String(current.maxAgeDays));
  const [showLocation, setShowLocation] = useState(current.showStationLocation);
  const [chosen, setChosen] = useState<readonly string[]>(current.products);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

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

  const known = new Set([...rules, ...channels].map((choice) => choice.selector));
  const others: readonly Choice[] = chosen
    .filter((selector) => !known.has(selector))
    .map((selector) => ({ selector, label: parseSelector(selector)?.value ?? selector }));

  const toggle = (selector: string, on: boolean) => {
    setChosen((list) => (on ? (list.includes(selector) ? list : [...list, selector]) : list.filter((item) => item !== selector)));
  };

  const maxAgeDays = days(daysText);
  const pageAddress = `${window.location.origin}${PUBLIC_PAGE_PATH}`;

  const save = async () => {
    if (maxAgeDays === null) return;
    setSaving(true);
    setFailure(null);
    const values = {
      ...images,
      publicGallery: {
        enabled,
        title: title.trim(),
        products: [...chosen],
        maxAgeDays,
        showStationLocation: showLocation,
      },
    };
    try {
      const result = await api.saveConfigSection('images', values, revision);
      onSaved(result, values);
      toasts.notify({ role: 'success', message: t('publicGalleryAdmin.saved') });
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        onConflict();
      } else {
        setFailure(isApiClientError(error) && error.fields[0] !== undefined ? error.fields[0].message : t('publicGalleryAdmin.saveFailed'));
      }
    } finally {
      setSaving(false);
    }
  };

  const group = (legend: string, choices: readonly Choice[], empty: string | null) => (
    <fieldset className="kind-list public-gallery-products">
      <legend className="field-label">{legend}</legend>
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
      {failure !== null && (
        <Alert tone="error" title={t('publicGalleryAdmin.saveFailed')}>
          {failure}
        </Alert>
      )}
      <FormGrid>
        <div className="field field-full">
          <Switch
            label={t('publicGalleryAdmin.enabled')}
            help={t('publicGalleryAdmin.enabledHelp')}
            checked={enabled}
            onChange={(event) => {
              setEnabled(event.target.checked);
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
        <Field label={t('publicGalleryAdmin.galleryTitle')} help={t('publicGalleryAdmin.galleryTitleHelp')}>
          {(control) => (
            <Input
              {...control}
              value={title}
              maxLength={MAX_TITLE_CHARS}
              onChange={(event) => {
                setTitle(event.target.value);
              }}
            />
          )}
        </Field>
        <Field
          label={t('publicGalleryAdmin.maxAgeDays')}
          help={t('publicGalleryAdmin.maxAgeDaysHelp')}
          error={maxAgeDays === null ? t('publicGalleryAdmin.daysInvalid') : undefined}
        >
          {(control) => (
            <Input
              {...control}
              inputMode="numeric"
              value={daysText}
              onChange={(event) => {
                setDaysText(event.target.value);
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
              setShowLocation(event.target.checked);
            }}
          />
        </div>
        <div className="field field-full">
          <span className="field-label">{t('publicGalleryAdmin.products')}</span>
          <p className="field-help">{t('publicGalleryAdmin.productsHelp')}</p>
          <div className="public-gallery-groups">
            {group(t('publicGalleryAdmin.rules'), rules, t('publicGalleryAdmin.noRules'))}
            {group(t('publicGalleryAdmin.channels'), channels, facets.status === 'loading' ? null : t('publicGalleryAdmin.noChannels'))}
            {others.length > 0 && group(t('publicGalleryAdmin.others'), others, null)}
          </div>
        </div>
      </FormGrid>
      {enabled && chosen.length === 0 && <Alert tone="attention">{t('publicGalleryAdmin.nothingChosen')}</Alert>}
      <p className="field-help">{t('publicGalleryAdmin.proxyNote')}</p>
      <Button
        disabled={saving || maxAgeDays === null}
        onClick={() => {
          void save();
        }}
      >
        {t('publicGalleryAdmin.save')}
      </Button>
    </section>
  );
}
