// SPDX-License-Identifier: GPL-3.0-or-later

import { Download, LoaderCircle } from 'lucide-react';
import { useRef, useState } from 'react';

import { presentApiError } from '../../api/present';
import { Can } from '../../app/permissions';
import { Icon } from '../../components/Icon';
import { Button } from '../../components/Button';
import { useI18n } from '../../i18n/useI18n';
import type { ExportResult, SearchBody, TextSearchApi } from './textSearchApi';

type State =
  | { readonly status: 'idle' }
  | { readonly status: 'preparing'; readonly format: string }
  | { readonly status: 'done'; readonly format: string; readonly result: ExportResult }
  | { readonly status: 'failed'; readonly message: string };

interface TextSearchExportProps {
  readonly api: Pick<TextSearchApi, 'exportSearch'>;
  /** The search to export: the same body as the table without the page. */
  readonly body: SearchBody;
  readonly formats: readonly string[];
  /** The rows the search matches, `null` when they were not counted. */
  readonly total: number | null;
  readonly limit: number;
  /** Starts the download of a file in the browser; the default makes a link to the object. */
  readonly save?: (result: ExportResult) => void;
}

/** Hands the file to the browser: a link to an object URL that is clicked and released. */
export function saveFile(result: ExportResult): void {
  const url = URL.createObjectURL(result.blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = result.fileName;
  link.rel = 'noopener';
  document.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 30_000);
}

/**
 * The export of the search (task 379): CSV and JSON of everything the filter matches, not only the
 * page. A button is disabled with the reason written next to it (nothing to export, or more rows than
 * the server's limit: narrow the filter). The states are *preparing* (the file is built while the
 * server streams it), *done* with the file name and the rows, and *failed* with the server's reason.
 * Only a user who may export files (`images.export`) sees it.
 */
export function TextSearchExport(props: TextSearchExportProps) {
  return (
    <Can permission="images.export">
      <ExportBody {...props} />
    </Can>
  );
}

function ExportBody({ api, body, formats, total, limit, save = saveFile }: TextSearchExportProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const [state, setState] = useState<State>({ status: 'idle' });
  const running = useRef(false);
  const reason =
    total === 0
      ? t('textSearch.export.empty')
      : total !== null && total > limit
        ? t('textSearch.export.tooMany', { limit: formatNumber(limit) })
        : null;
  const start = (format: string) => {
    if (running.current || reason !== null) return;
    running.current = true;
    setState({ status: 'preparing', format });
    api.exportSearch({ ...body, format }).then(
      (result) => {
        running.current = false;
        save(result);
        setState({ status: 'done', format, result });
      },
      (error: unknown) => {
        running.current = false;
        setState({ status: 'failed', message: presentApiError(error, i18n).message });
      },
    );
  };
  return (
    <div className="ts-export" role="group" aria-label={t('textSearch.export.title')}>
      {formats.map((format) => (
        <Button
          key={format}
          size="small"
          disabled={reason !== null || state.status === 'preparing'}
          onClick={() => {
            start(format);
          }}
        >
          <Icon icon={state.status === 'preparing' && state.format === format ? LoaderCircle : Download} />
          {t(format === 'json' ? 'textSearch.export.json' : 'textSearch.export.csv')}
        </Button>
      ))}
      <span className="ts-export-state" role="status">
        {reason ??
          (state.status === 'preparing'
            ? t('textSearch.export.preparing')
            : state.status === 'done'
              ? t('textSearch.export.done', {
                  name: state.result.fileName,
                  rows: formatNumber(state.result.rows ?? 0),
                }) + (state.result.truncated ? ` ${t('textSearch.export.truncated')}` : '')
              : state.status === 'failed'
                ? state.message
                : total === null
                  ? t('textSearch.export.unknownTotal')
                  : t('textSearch.export.count', { count: total }))}
      </span>
    </div>
  );
}
