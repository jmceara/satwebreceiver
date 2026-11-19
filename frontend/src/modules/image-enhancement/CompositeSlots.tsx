// SPDX-License-Identifier: GPL-3.0-or-later

import { ExternalLink } from 'lucide-react';
import { useId } from 'react';
import { Link, type To } from 'react-router';

import type { CompositeModeType, CompositeProblems, CompositeResolution, ResolvedSlot } from '../../api/composite';
import type { RequestResult } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { isInfrared, offsetSeconds } from './composition';
import { parseSlot } from './composite';
import { useCompositeReasonText, useSlotLabel } from './compositeText';

interface CompositeSlotsProps {
  /** The resolution of the recipe chosen on the scan; `null` while no recipe is chosen. */
  readonly resolution: RequestResult<CompositeResolution | null>;
  readonly toleranceSeconds: number;
  readonly mode: CompositeModeType | null;
  readonly problems: CompositeProblems;
  readonly viewerTo: (id: string) => To;
}

/** The status of the file the scan gives a slot, with the reason where there is none. */
function Status({ entry, props }: { readonly entry: ResolvedSlot; readonly props: CompositeSlotsProps }) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const reasonText = useCompositeReasonText();
  const slotLabel = useSlotLabel();
  if (entry.status === 'found' && entry.product !== undefined) {
    const { product } = entry;
    const seconds = offsetSeconds(product.offsetMs);
    return (
      <p className="composition-status" data-status="found">
        <Badge tone="success">{t('imageEnhancement.composition.status.found')}</Badge>{' '}
        <span>
          {t('imageEnhancement.composition.status.foundText', {
            time: formatDateTime(new Date(product.time), 'utc'),
            offset: seconds === 0 ? '0' : seconds > 0 ? `+${formatNumber(seconds)}` : formatNumber(seconds),
          })}
        </span>{' '}
        <Link className="composition-open" to={props.viewerTo(product.id)}>
          <Icon icon={ExternalLink} />
          {t('imageEnhancement.composite.slots.openSource', {
            slot: slotLabel(entry.slot),
          })}
        </Link>
      </p>
    );
  }
  const refused = entry.status === 'refused';
  return (
    <p className="composition-status" data-status={entry.status}>
      <Badge tone={refused ? 'error' : 'attention'}>
        {t(refused ? 'imageEnhancement.composition.status.refused' : 'imageEnhancement.composition.status.missing')}
      </Badge>{' '}
      <span>
        {entry.reason === undefined
          ? t('imageEnhancement.composition.status.noReason')
          : reasonText(entry.reason, entry.channel, props.toleranceSeconds)}
      </span>
    </p>
  );
}

function Slot({ entry, props }: { readonly entry: ResolvedSlot; readonly props: CompositeSlotsProps }) {
  const { t } = useI18n();
  const reasonText = useCompositeReasonText();
  const slotLabel = useSlotLabel();
  const titleId = useId();
  const { mode, problems, toleranceSeconds } = props;
  const parsed = parseSlot(entry.slot);
  const part = parsed?.part ?? entry.part;
  // What the slot is for depends on the mode: the day side and the night side, the picture underneath and the one laid over.
  const hint = mode === null ? null : t(`imageEnhancement.composite.slots.hint.${mode}.${part}`);
  const refusal = problems.sources[entry.slot];
  return (
    <section className="composition-role" aria-labelledby={`${titleId}-title`} data-slot={entry.slot}>
      <h3 id={`${titleId}-title`} className="enhance-tables-subtitle">
        {slotLabel(entry.slot, entry.channel)}
      </h3>
      {hint !== null && <p className="enhance-note">{hint}</p>}
      <Status entry={entry} props={props} />
      {refusal !== undefined && (
        <p className="field-error" role="alert" data-problem="source">
          {t('imageEnhancement.composition.roles.refusedBy', {
            reason: reasonText(refusal, entry.channel, toleranceSeconds),
          })}
        </p>
      )}
      {isInfrared(entry.channel) && <p className="enhance-note">{t('imageEnhancement.composite.slots.infrared')}</p>}
    </section>
  );
}

/**
 * The files a recipe is made from (task 247): one original of the scan of the image for each slot of the recipe (`base.red`,
 * `base.green`, `base.blue` for a false colour, `top` for a channel), or the reason the scan has none. The scan decides, the
 * operator does not pick the files: a recipe asks for channels, and the originals of the scan with those channels are the
 * sources.
 */
export function CompositeSlots(props: CompositeSlotsProps) {
  const { t } = useI18n();
  const reasonText = useCompositeReasonText();
  const { resolution, toleranceSeconds, problems } = props;
  let body;
  if (resolution.status === 'error') {
    body = <ErrorBlock error={resolution.error} onRetry={resolution.reload} />;
  } else if (resolution.status === 'loading') {
    body = <LoadingIndicator />;
  } else if (resolution.data === null) {
    body = <p className="enhance-note">{t('imageEnhancement.composite.slots.choose')}</p>;
  } else {
    body = (
      <>
        {resolution.data.slots.map((entry) => (
          <Slot key={entry.slot} entry={entry} props={props} />
        ))}
        {problems.sourcesGeneral.map((problem) => (
          <Alert key={`${problem.field}:${problem.code}`} tone="attention">
            {reasonText(problem, '', toleranceSeconds)}
          </Alert>
        ))}
      </>
    );
  }
  return (
    <Card>
      <CardHeader
        title={t('imageEnhancement.composite.slots.title')}
        subtitle={t('imageEnhancement.composite.slots.subtitle', {
          seconds: toleranceSeconds,
        })}
      />
      <CardBody>
        <div className="composition-roles" aria-busy={resolution.status === 'loading'}>
          {body}
        </div>
      </CardBody>
    </Card>
  );
}
