// SPDX-License-Identifier: GPL-3.0-or-later

import { Download, ExternalLink, ImageIcon, Upload } from 'lucide-react';
import { useState } from 'react';
import { Link, type To } from 'react-router';

import { enhancementPictureUrl, type ChainStep, type EnhancementVersion, type OperationInfo } from '../../api/enhancement';
import { versionDownloadUrl } from '../../api/products';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { formatBytes } from '../../components/bytes';
import type { RequestResult } from '../../api/useRequest';
import { useI18n } from '../../i18n/useI18n';
import { decimalsOf, toDisplay } from './chain';
import type { Names } from './useNames';

/** What a step does, in words: its name and the value of each parameter. */
export function StepSummary({ step, operations, names }: { readonly step: ChainStep; readonly operations: readonly OperationInfo[]; readonly names: Names }) {
  const { t, formatNumber } = useI18n();
  const operation = operations.find((candidate) => candidate.id === step.id);
  const parts =
    operation === undefined
      ? []
      : operation.parameters.map((descriptor) => {
          const value = step.parameters[descriptor.name];
          let shown: string;
          if (descriptor.type === 'integer' && typeof value === 'number') {
            const decimals = decimalsOf(descriptor.scale);
            shown = formatNumber(toDisplay(value, descriptor.scale), { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
            if (descriptor.unit !== '') shown = `${shown} ${descriptor.unit}`;
          } else if (descriptor.type === 'boolean') {
            shown = value === true ? t('imageEnhancement.values.yes') : t('imageEnhancement.values.no');
          } else if (descriptor.type === 'choice' && typeof value === 'string') {
            shown = names.choice(step.id, descriptor, value);
          } else {
            shown = String(value);
          }
          return `${names.parameter(step.id, descriptor.name)}: ${shown}`;
        });
  return (
    <>
      <strong>{names.operation(step.id)}</strong>
      {parts.length > 0 && <span className="enhance-summary-values"> ({parts.join('; ')})</span>}
    </>
  );
}

/** The steps of a stored chain, in order. */
export function ChainSummary({ chain, operations, names }: { readonly chain: readonly ChainStep[]; readonly operations: readonly OperationInfo[]; readonly names: Names }) {
  return (
    <ol className="enhance-summary">
      {chain.map((step, index) => (
        <li key={`${String(index)}:${step.id}`}>
          <StepSummary step={step} operations={operations} names={names} />
        </li>
      ))}
    </ol>
  );
}

interface VersionCardProps {
  readonly productId: string;
  readonly version: EnhancementVersion;
  readonly operations: readonly OperationInfo[];
  readonly names: Names;
  readonly onLoad: (chain: readonly ChainStep[]) => void;
  readonly highlighted: boolean;
  /** The viewer of a version: it is an indexed product, so the viewer opens it like any other image. */
  readonly viewerTo: (id: string) => To;
}

function VersionCard({ productId, version, operations, names, onLoad, highlighted, viewerTo }: VersionCardProps) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const [picture, setPicture] = useState(false);
  const { chain } = version;
  return (
    <li className="enhance-version" data-highlighted={highlighted ? 'true' : undefined} data-version={version.id}>
      <div className="enhance-version-head">
        <span className="enhance-version-name">{version.fileName}</span>
        {!version.available && <Badge tone="error">{t('imageEnhancement.versions.missing')}</Badge>}
        {highlighted && <Badge tone="success">{t('imageEnhancement.versions.new')}</Badge>}
      </div>
      <p className="enhance-version-facts">
        {version.widthPx !== null && version.heightPx !== null
          ? `${formatNumber(version.widthPx)} × ${formatNumber(version.heightPx)} px · `
          : ''}
        {version.bitDepth !== null ? t('imageEnhancement.versions.bits', { bits: version.bitDepth }) + ' · ' : ''}
        {formatBytes(version.sizeBytes, formatNumber)} · <time dateTime={version.createdAt}>{formatDateTime(new Date(version.createdAt), 'utc')}</time>
      </p>
      <p className="enhance-version-facts">
        {t('imageEnhancement.versions.checksum', { algorithm: version.checksumAlgorithm })}{' '}
        <code className="enhance-checksum">{version.checksum.slice(0, 16)}…</code>
      </p>
      {chain === null ? (
        <p className="enhance-note">{t('imageEnhancement.versions.noChain')}</p>
      ) : (
        <ChainSummary chain={chain} operations={operations} names={names} />
      )}
      <div className="enhance-version-actions">
        <Button
          size="small"
          variant="secondary"
          aria-expanded={picture}
          disabled={!version.available}
          onClick={() => {
            setPicture((value) => !value);
          }}
        >
          <Icon icon={ImageIcon} />
          {t(picture ? 'imageEnhancement.versions.hidePicture' : 'imageEnhancement.versions.showPicture')}
        </Button>
        <Link className="button button-secondary button-small" to={viewerTo(version.id)}>
          <Icon icon={ExternalLink} />
          {t('imageEnhancement.versions.openViewer')}
        </Link>
        <a className="button button-secondary button-small" href={versionDownloadUrl(productId, version.id)} download>
          <Icon icon={Download} />
          {t('imageEnhancement.versions.download')}
        </a>
        {chain !== null && (
          <Button
            size="small"
            variant="secondary"
            onClick={() => {
              onLoad(chain);
            }}
          >
            <Icon icon={Upload} />
            {t('imageEnhancement.versions.load')}
          </Button>
        )}
      </div>
      {picture && (
        <img
          className="enhance-image enhance-version-image"
          src={enhancementPictureUrl(productId, version.id, 1024)}
          alt={t('imageEnhancement.versions.pictureAlt', { name: version.fileName })}
        />
      )}
    </li>
  );
}

interface SavedVersionsProps {
  readonly productId: string;
  readonly request: RequestResult<readonly EnhancementVersion[]>;
  readonly operations: readonly OperationInfo[];
  readonly names: Names;
  readonly onLoad: (chain: readonly ChainStep[]) => void;
  /** The version that was just stored, marked in the list. */
  readonly highlight: string | null;
  readonly viewerTo: (id: string) => To;
  /** The gallery filtered to the enhanced versions. */
  readonly galleryTo: To;
}

/** The derived versions of the product made by enhancement, each with the chain that made it. */
export function SavedVersions({ productId, request, operations, names, onLoad, highlight, viewerTo, galleryTo }: SavedVersionsProps) {
  const { t } = useI18n();
  let body;
  if (request.status === 'error' && request.data === null) {
    body = <ErrorBlock error={request.error} onRetry={request.reload} />;
  } else if (request.data === null) {
    body = <LoadingIndicator />;
  } else if (request.data.length === 0) {
    body = (
      <EmptyState icon={ImageIcon} title={t('imageEnhancement.versions.emptyTitle')}>
        {t('imageEnhancement.versions.emptyText')}
      </EmptyState>
    );
  } else {
    body = (
      <ul className="enhance-versions">
        {request.data.map((version) => (
          <VersionCard
            key={version.id}
            productId={productId}
            version={version}
            operations={operations}
            names={names}
            onLoad={onLoad}
            highlighted={version.id === highlight}
            viewerTo={viewerTo}
          />
        ))}
      </ul>
    );
  }
  return (
    <Card>
      <CardHeader title={t('imageEnhancement.versions.title')} subtitle={t('imageEnhancement.versions.subtitle')} />
      <CardBody>
        {body}
        <p className="enhance-note">
          {t('imageEnhancement.versions.listedInGallery')}{' '}
          <Link to={galleryTo}>{t('imageEnhancement.versions.openGallery')}</Link>
        </p>
      </CardBody>
    </Card>
  );
}
