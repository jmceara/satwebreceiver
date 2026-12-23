// SPDX-License-Identifier: GPL-3.0-or-later

import { Download } from 'lucide-react';

import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { EXPORT_ROW_LIMIT, exportUrl, type ExportFormat, type ReceptionView } from './receptionHistory';

const FORMATS: readonly ExportFormat[] = ['csv', 'json'];

/**
 * The export of the history (task 351): two download links, CSV and JSON, for the receptions the filters
 * match (not only the page on screen), saying how many rows the file will hold and that a longer history is
 * cut at the limit. The links are the server's streamed download; the unit and the meaning of every column
 * are in the user guide.
 */
export function ReceptionExport({ view, total }: { readonly view: ReceptionView; readonly total: number }) {
  const { t, formatNumber } = useI18n();
  const rows = Math.min(total, EXPORT_ROW_LIMIT);
  return (
    <div className="reception-export" role="group" aria-label={t('receptionHistory.export.title')}>
      <span className="reception-export-count">{t('receptionHistory.export.count', { count: rows })}</span>
      {FORMATS.map((format) => (
        <a key={format} className="button button-secondary button-small" href={exportUrl(view, format)} download>
          <Icon icon={Download} />
          {t(`receptionHistory.export.${format}`)}
        </a>
      ))}
      <p className="reception-export-note">
        {t('receptionHistory.export.hint')}
        {total > EXPORT_ROW_LIMIT && ` ${t('receptionHistory.export.truncated', { limit: formatNumber(EXPORT_ROW_LIMIT) })}`}
      </p>
    </div>
  );
}
