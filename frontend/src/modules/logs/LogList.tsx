// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronDown, ChevronRight } from 'lucide-react';
import { Fragment, useState } from 'react';

import type { LogEntry } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { entryKey, levelTone, timeText } from './logsModel';

/** The structured fields of an entry, as the server recorded them. */
function EntryDetail({ entry }: { readonly entry: LogEntry }) {
  const { t } = useI18n();
  const fields = Object.entries(entry.fields);
  return (
    <div className="logs-detail">
      <p className="logs-detail-message">{entry.message}</p>
      {fields.length === 0 ? (
        <p className="logs-note">{t('logs.detail.noFields')}</p>
      ) : (
        <dl className="logs-fields">
          {fields.map(([name, value]) => (
            <Fragment key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </Fragment>
          ))}
        </dl>
      )}
      <p className="logs-note">
        {t('logs.detail.origin', { time: entry.time, sequence: entry.seq })}
      </p>
    </div>
  );
}

interface LogListProps {
  readonly entries: readonly LogEntry[];
  /** Accessible name of the table, already translated. */
  readonly label: string;
}

/** The entries as a table: time, level, category and message; an entry opens to show its fields. */
export function LogList({ entries, label }: LogListProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const flip = (key: string) => {
    setOpen((current) => {
      const next = new Set(current);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  };
  return (
    <div className="logs-table-wrap">
      <table className="logs-table" aria-label={label}>
        <thead>
          <tr>
            <th scope="col">{t('logs.table.time')}</th>
            <th scope="col">{t('logs.table.level')}</th>
            <th scope="col">{t('logs.table.category')}</th>
            <th scope="col">{t('logs.table.message')}</th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => {
            const key = entryKey(entry);
            const expanded = open.has(key);
            return (
              <Fragment key={key}>
                <tr className={`logs-row logs-${entry.level}`}>
                  <td className="logs-time">{timeText(entry.time)}</td>
                  <td>
                    <Badge tone={levelTone(entry.level)}>{t(`logs.level.${entry.level}`)}</Badge>
                  </td>
                  <td>{entry.category}</td>
                  <td className="logs-message">
                    <button
                      type="button"
                      className="logs-expand"
                      aria-expanded={expanded}
                      onClick={() => {
                        flip(key);
                      }}
                    >
                      <Icon icon={expanded ? ChevronDown : ChevronRight} />
                      {/* The name starts with the visible message (WCAG 2.5.3), then says what the button does. */}
                      <span>{entry.message}</span>
                      <span className="visually-hidden">
                        {', '}
                        {t(expanded ? 'logs.detail.hide' : 'logs.detail.show', { time: timeText(entry.time) })}
                      </span>
                    </button>
                  </td>
                </tr>
                {expanded && (
                  <tr className="logs-detail-row">
                    <td colSpan={4}>
                      <EntryDetail entry={entry} />
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
