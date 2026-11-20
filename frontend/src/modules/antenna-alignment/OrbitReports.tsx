// SPDX-License-Identifier: GPL-3.0-or-later

import type { OrbitalRefreshReport, OrbitalRejectedItem, OrbitalStoredItem } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { humanAge } from './orbitModel';

/** The texts the Orbit page builds from the values of the API. */
export function useOrbitText() {
  const { t, has, formatDateTime } = useI18n();
  return {
    /** The translated text of an error or rejection code; the detail the server sent when the code has no text. */
    message: (code: string, detail: string): string => {
      const key = `errors.${code}`;
      if (has(key)) return t(key as TranslationKey);
      return detail === '' ? t('errors.unknown') : detail;
    },
    /** An age in seconds as minutes, hours or days. */
    age: (seconds: number): string => {
      const { unit, count } = humanAge(seconds);
      switch (unit) {
        case 'underMinute':
          return t('antennaAlignment.orbit.elements.ageUnderMinute');
        case 'minutes':
          return t('antennaAlignment.orbit.elements.ageMinutes', { count });
        case 'hours':
          return t('antennaAlignment.orbit.elements.ageHours', { count });
        case 'days':
          return t('antennaAlignment.orbit.elements.ageDays', { count });
      }
    },
    /** A time as UTC, with the reference in the text; the text itself when it is not a time. */
    time: (value: string): string => {
      const date = new Date(value);
      return Number.isNaN(date.getTime()) ? value : formatDateTime(date, 'utc');
    },
    /** The name of a source: the upload has a name of its own, a configured source shows its identifier. */
    source: (id: string): string => (id === 'upload' ? t('antennaAlignment.orbit.report.sourceUpload') : id),
  };
}

/** What each stored set did: inserted, replaced, refreshed, kept the newer or found the store full. */
export function StoredList({ items, emptyText }: { readonly items: readonly OrbitalStoredItem[]; readonly emptyText: string }) {
  const { t } = useI18n();
  const text = useOrbitText();
  if (items.length === 0) return <p className="field-note">{emptyText}</p>;
  return (
    <ul className="orbit-items">
      {items.map((item, index) => (
        <li key={`${String(item.noradId)}-${item.source}-${String(index)}`}>
          {t('antennaAlignment.orbit.report.stored', {
            norad: String(item.noradId),
            source: text.source(item.source),
            outcome: t(`antennaAlignment.orbit.report.outcomes.${item.outcome}` as TranslationKey),
          })}
        </li>
      ))}
    </ul>
  );
}

/** The entries of a file or an answer that were refused, each with the reason by code. */
export function RejectedList({ items }: { readonly items: readonly OrbitalRejectedItem[] }) {
  const { t } = useI18n();
  const text = useOrbitText();
  if (items.length === 0) return null;
  return (
    <section aria-label={t('antennaAlignment.orbit.report.rejectedTitle')} className="orbit-block">
      <h4 className="orbit-subheading">{t('antennaAlignment.orbit.report.rejectedTitle')}</h4>
      <ul className="orbit-items">
        {items.map((item, index) => {
          const message = text.message(item.code, item.detail);
          return (
            <li key={`${String(item.position)}-${String(index)}`}>
              {item.label === null
                ? t('antennaAlignment.orbit.report.rejected', { position: item.position, message })
                : t('antennaAlignment.orbit.report.rejectedLabeled', { position: item.position, label: item.label, message })}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** The sets that were read but are for satellites the station does not track. */
export function IgnoredNote({ count }: { readonly count: number }) {
  const { t } = useI18n();
  if (count === 0) return null;
  return <p className="field-note">{t('antennaAlignment.orbit.report.ignored', { count })}</p>;
}

/** The last refresh from the network: who started it, when, how many requests, what was stored and what went wrong. */
export function RefreshReportView({ report }: { readonly report: OrbitalRefreshReport }) {
  const { t, formatNumber } = useI18n();
  const text = useOrbitText();
  return (
    <div className="orbit-block" data-testid="orbit-refresh-report">
      <dl className="orbit-facts">
        <dt>{t('antennaAlignment.orbit.refresh.trigger')}</dt>
        <dd>{t(`antennaAlignment.orbit.refresh.triggers.${report.trigger}` as TranslationKey)}</dd>
        <dt>{t('antennaAlignment.orbit.refresh.started')}</dt>
        <dd>{text.time(report.startedAt)}</dd>
        <dt>{t('antennaAlignment.orbit.refresh.finished')}</dt>
        <dd>{text.time(report.finishedAt)}</dd>
        <dt>{t('antennaAlignment.orbit.refresh.requests')}</dt>
        <dd>{formatNumber(report.requests)}</dd>
        <dt>{t('antennaAlignment.orbit.refresh.ignored')}</dt>
        <dd>{formatNumber(report.ignored)}</dd>
      </dl>
      <h4 className="orbit-subheading">{t('antennaAlignment.orbit.refresh.storedTitle')}</h4>
      <StoredList items={report.stored} emptyText={t('antennaAlignment.orbit.refresh.storedNone')} />
      <IgnoredNote count={report.ignored} />
      {report.errors.length > 0 && (
        <section aria-label={t('antennaAlignment.orbit.refresh.errorsTitle')} className="orbit-block">
          <h4 className="orbit-subheading">{t('antennaAlignment.orbit.refresh.errorsTitle')}</h4>
          <ul className="orbit-items">
            {report.errors.map((error, index) => {
              const message = text.message(error.code, error.detail);
              return (
                <li key={`${error.source}-${String(error.noradId)}-${String(index)}`}>
                  {error.noradId === null
                    ? t('antennaAlignment.orbit.refresh.errorSource', { source: text.source(error.source), message })
                    : t('antennaAlignment.orbit.refresh.errorSourceSatellite', {
                        source: text.source(error.source),
                        norad: String(error.noradId),
                        message,
                      })}
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <RejectedList items={report.rejected} />
    </div>
  );
}
