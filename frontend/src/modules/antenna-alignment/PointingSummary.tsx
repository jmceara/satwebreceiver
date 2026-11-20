// SPDX-License-Identifier: GPL-3.0-or-later

import { Copy, Printer } from 'lucide-react';
import { useState } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { Modal } from '../../components/Modal';
import { useI18n } from '../../i18n/useI18n';
import { summaryText, type PointingRow, type PointingTexts } from './pointingText';

interface Props {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly texts: PointingTexts;
}

type CopyOutcome = 'copied' | 'unavailable' | null;

function RowList({ title, rows }: { readonly title: string; readonly rows: readonly PointingRow[] }) {
  return (
    <section className="pointing-summary-block" aria-label={title}>
      <h3 className="pointing-summary-heading">{title}</h3>
      <dl className="pointing-facts">
        {rows.map((row) => (
          <div key={row.id} className="pointing-fact">
            <dt>{row.label}</dt>
            <dd>{row.value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

/**
 * The summary of the pointing: every value with the satellite, the UTC time, the sources and the ages, as a card that
 * can be printed (the print style shows only this card) or copied as text. Nothing leaves the browser and the station
 * location is not in it.
 */
export function PointingSummary({ open, onClose, texts }: Props) {
  const { t } = useI18n();
  const [outcome, setOutcome] = useState<CopyOutcome>(null);
  const labels = {
    angles: t('antennaAlignment.pointing.summary.angles'),
    tolerance: t('antennaAlignment.pointing.summary.tolerance'),
    position: t('antennaAlignment.pointing.summary.position'),
    warnings: t('antennaAlignment.pointing.summary.warnings'),
  };
  const title = t('antennaAlignment.pointing.summary.title');

  const copy = async () => {
    const text = summaryText(title, texts, labels);
    try {
      // `navigator.clipboard` is absent outside a secure context: the call then throws and the message says so.
      await navigator.clipboard.writeText(text);
      setOutcome('copied');
    } catch {
      setOutcome('unavailable');
    }
  };

  return (
    <Modal
      open={open}
      title={title}
      size="large"
      closeLabel={t('common.close')}
      onClose={() => {
        setOutcome(null);
        onClose();
      }}
      footer={
        <>
          <Button
            variant="secondary"
            onClick={() => {
              window.print();
            }}
          >
            <Icon icon={Printer} />
            {t('antennaAlignment.pointing.summary.print')}
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              void copy();
            }}
          >
            <Icon icon={Copy} />
            {t('antennaAlignment.pointing.summary.copy')}
          </Button>
        </>
      }
    >
      <div className="pointing-summary" data-testid="pointing-summary">
        <p className="pointing-summary-intro">{t('antennaAlignment.pointing.summary.intro')}</p>
        <RowList title={t('antennaAlignment.pointing.summary.satellite')} rows={texts.header} />
        <RowList title={labels.angles} rows={texts.angles} />
        <RowList title={labels.tolerance} rows={texts.tolerance} />
        <RowList title={labels.position} rows={texts.position} />
        {texts.warnings.length > 0 && (
          <section className="pointing-summary-block" aria-label={labels.warnings}>
            <h3 className="pointing-summary-heading">{labels.warnings}</h3>
            <ul>
              {texts.warnings.map((warning) => (
                <li key={warning}>{warning}</li>
              ))}
            </ul>
          </section>
        )}
        {texts.notes.map((note) => (
          <p key={note} className="field-note">
            {note}
          </p>
        ))}
      </div>
      {outcome === 'copied' && <Alert tone="success">{t('antennaAlignment.pointing.summary.copied')}</Alert>}
      {outcome === 'unavailable' && <Alert tone="attention">{t('antennaAlignment.pointing.summary.copyUnavailable')}</Alert>}
    </Modal>
  );
}
