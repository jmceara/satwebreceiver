// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronDown, Download } from 'lucide-react';
import { useCallback, useEffect, useId, useRef, useState, type FocusEvent, type KeyboardEvent } from 'react';

import type { ApiClient } from '../api/client';
import { Can } from '../app/permissions';
import { downloadUrl, versionDownloadUrl } from '../api/products';
import type { DerivedExport, ProductExports } from '../api/types';
import { useRequest } from '../api/useRequest';
import { useI18n } from '../i18n/useI18n';
import { Alert } from './Alert';
import { Badge } from './Badge';
import { formatBytes } from './bytes';
import { ErrorBlock } from './ErrorBlock';
import { Icon } from './Icon';
import { LoadingIndicator } from './LoadingIndicator';

/** What the export menu needs from the application. */
export type ExportApi = Pick<ApiClient, 'getProductExports'>;

/** Kinds of derived version the interface has a name for; any other kind is shown as the server states it. */
const KNOWN_KINDS = ['display-rendition'] as const;

/** The name of an algorithm as it is written: `sha256` is SHA-256. */
export function algorithmName(algorithm: string): string {
  const match = /^sha(\d+)$/i.exec(algorithm);
  return match === null ? algorithm.toUpperCase() : `SHA-${match[1] ?? ''}`;
}

function Original({ id, anchor, original }: { readonly id: string; readonly anchor: string; readonly original: ProductExports['original'] }) {
  const { t, formatNumber } = useI18n();
  return (
    <section className="export-section" aria-labelledby={`${anchor}-original`}>
      <h3 className="export-heading" id={`${anchor}-original`}>
        {t('export.original')}
      </h3>
      <p className="export-hint">{t('export.originalHint')}</p>
      {original.incomplete && (
        <Alert tone="attention" title={t('export.incompleteTitle')}>
          {t('export.incompleteText')}
        </Alert>
      )}
      {original.available ? (
        <a className="button button-primary button-small export-action" href={downloadUrl(id)} download={original.fileName}>
          <Icon icon={Download} />
          {t('export.downloadOriginal')}
        </a>
      ) : (
        <Alert tone="error" title={t('export.missingTitle')}>
          {t('export.missingText')}
        </Alert>
      )}
      <dl className="export-facts">
        <div>
          <dt>{t('export.fileName')}</dt>
          <dd className="export-mono">{original.fileName}</dd>
        </div>
        <div>
          <dt>{t('export.size')}</dt>
          <dd className="export-mono">{formatBytes(original.sizeBytes, formatNumber)}</dd>
        </div>
        <div>
          <dt>{t('export.checksum', { algorithm: algorithmName(original.checksumAlgorithm) })}</dt>
          <dd className="export-mono export-checksum">{original.checksum}</dd>
        </div>
      </dl>
      <p className="export-hint">{t('export.verifyHint')}</p>
    </section>
  );
}

function Derived({ id, version }: { readonly id: string; readonly version: DerivedExport }) {
  const { t, formatNumber } = useI18n();
  const known = (KNOWN_KINDS as readonly string[]).includes(version.kind);
  const kind = known ? t(`export.kind.${version.kind as (typeof KNOWN_KINDS)[number]}`) : version.kind;
  const facts = [
    version.format === null ? null : version.format.toUpperCase(),
    version.widthPx !== null && version.heightPx !== null
      ? `${formatNumber(version.widthPx)} × ${formatNumber(version.heightPx)} px`
      : null,
    formatBytes(version.sizeBytes, formatNumber),
  ].filter((part): part is string => part !== null);
  return (
    <li className="export-version">
      <div className="export-version-head">
        <Badge tone="info">{t('export.derivedLabel', { kind })}</Badge>
        <span className="export-mono export-facts-line">{facts.join(' · ')}</span>
      </div>
      {version.available ? (
        <a
          className="button button-secondary button-small export-action"
          href={versionDownloadUrl(id, version.id)}
          download={version.fileName}
          aria-label={t('export.downloadDerivedNamed', { kind })}
        >
          <Icon icon={Download} />
          {t('export.downloadDerived')}
        </a>
      ) : (
        <p className="export-hint">{t('export.versionMissing')}</p>
      )}
    </li>
  );
}

function Panel({ id, api, panelId }: { readonly id: string; readonly api: ExportApi; readonly panelId: string }) {
  const { t } = useI18n();
  const load = useCallback((signal: AbortSignal) => api.getProductExports(id, { signal }), [api, id]);
  const request = useRequest(load);
  if (request.data === null) {
    return request.status === 'error' ? (
      <ErrorBlock error={request.error} onRetry={request.reload} />
    ) : (
      <LoadingIndicator />
    );
  }
  const { original, derived } = request.data;
  return (
    <>
      <Original id={id} anchor={panelId} original={original} />
      <section className="export-section" aria-labelledby={`${panelId}-derived`}>
        <h3 className="export-heading" id={`${panelId}-derived`}>
          {t('export.derived')}
        </h3>
        <p className="export-hint">{t('export.derivedHint')}</p>
        {derived.length === 0 ? (
          <p className="export-hint">{t('export.noDerived')}</p>
        ) : (
          <ul className="export-versions">
            {derived.map((version) => (
              <Derived key={version.id} id={id} version={version} />
            ))}
          </ul>
        )}
      </section>
    </>
  );
}

interface ExportMenuProps {
  /** The product identifier. */
  readonly id: string;
  readonly api: ExportApi;
  /** What the product is, for the name of the button where there are many (a gallery card). */
  readonly name?: string | undefined;
}

/**
 * The export menu of a product (task 095): a button that opens a panel with "Download original" and the
 * derived versions, each labelled with its kind, format and size, the checksum of the original and its
 * algorithm, and a notice for an incomplete product. The list is asked for when the panel opens. The
 * downloads are links to the server, which streams the file; a file missing on disk is said so. Escape
 * closes the panel and returns the focus to the button, and so does leaving it with the keyboard.
 */
/** The download menu of a product; shown only to a user who may export files (`images.export`). */
export function ExportMenu(props: ExportMenuProps) {
  return (
    <Can permission="images.export">
      <ExportMenuBody {...props} />
    </Can>
  );
}

function ExportMenuBody({ id, api, name }: ExportMenuProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const panelId = useId();

  // A press outside the menu closes it; the focus stays where the person put it.
  useEffect(() => {
    if (!open) return undefined;
    const close = (event: MouseEvent) => {
      if (root.current !== null && event.target instanceof Node && !root.current.contains(event.target)) setOpen(false);
    };
    document.addEventListener('mousedown', close);
    return () => {
      document.removeEventListener('mousedown', close);
    };
  }, [open]);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape' && open) {
      event.stopPropagation();
      setOpen(false);
      button.current?.focus();
    }
  };
  const onBlur = (event: FocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (open && next instanceof Node && root.current !== null && !root.current.contains(next)) setOpen(false);
  };

  return (
    <div className="export-menu" ref={root} onKeyDown={onKeyDown} onBlur={onBlur}>
      <button
        ref={button}
        type="button"
        className="button button-secondary button-small"
        aria-expanded={open}
        aria-controls={panelId}
        aria-label={name === undefined ? undefined : t('export.menuFor', { name })}
        onClick={() => {
          setOpen((value) => !value);
        }}
      >
        <Icon icon={Download} />
        {t('export.button')}
        <Icon icon={ChevronDown} />
      </button>
      {open && (
        <div className="export-panel" id={panelId} role="group" aria-label={t('export.title')}>
          <Panel id={id} api={api} panelId={panelId} />
        </div>
      )}
    </div>
  );
}
