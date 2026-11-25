// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronDown, ChevronUp, ExternalLink } from 'lucide-react';
import { useId, useState } from 'react';
import { Link, type To } from 'react-router';

import { ROLES, type Resolution, type ResolvedRole, type Role, type ScanSibling, type ScanSiblings } from '../../api/composition';
import type { OperationList } from '../../api/enhancement';
import type { RequestResult } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { sortProblems, type EditorStep } from './chain';
import { ChainEditor, type ChainLabels } from './ChainEditor';
import {
  FINISH_OPERATIONS,
  ROLE_OPERATIONS,
  allowedOperations,
  isInfrared,
  offsetSeconds,
  resolvedRole,
  roleHasProblems,
  type CompositionProblems,
  type Draft,
} from './composition';
import { useReasonText, useRecipeProblemText } from './reasons';
import type { TableCatalog } from './TablePicker';
import type { Names } from './useNames';

/** The translated name of a role (`Red`, `Green`, `Blue`). */
export type RoleLabel = (role: Role) => string;

export function useRoleLabel(): RoleLabel {
  const { t } = useI18n();
  return (role) => t(`imageEnhancement.composition.role.${role}`);
}

interface CompositionRolesProps {
  readonly draft: Draft;
  readonly onChannel: (role: Role, channel: string) => void;
  readonly onSteps: (stage: Role | 'finish', steps: readonly EditorStep[]) => void;
  readonly siblings: RequestResult<ScanSiblings>;
  readonly resolution: RequestResult<Resolution | null>;
  readonly toleranceSeconds: number;
  readonly operations: OperationList;
  readonly names: Names;
  readonly catalog: TableCatalog;
  readonly nextKey: () => number;
  readonly problems: CompositionProblems;
  readonly viewerTo: (id: string) => To;
  readonly roleLabel: RoleLabel;
}

interface RoleSectionProps extends CompositionRolesProps {
  readonly role: Role;
}

/** The status of the file the scan gives a role, with the reason where there is none. */
function Status({ resolved, role, props }: { readonly resolved: ResolvedRole; readonly role: Role; readonly props: CompositionRolesProps }) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const reasonText = useReasonText();
  if (resolved.status === 'found' && resolved.product !== undefined) {
    const { product } = resolved;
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
          {t('imageEnhancement.composition.status.openSource', { role: props.roleLabel(role) })}
        </Link>
      </p>
    );
  }
  const refused = resolved.status === 'refused';
  return (
    <p className="composition-status" data-status={resolved.status}>
      <Badge tone={refused ? 'error' : 'attention'}>{t(refused ? 'imageEnhancement.composition.status.refused' : 'imageEnhancement.composition.status.missing')}</Badge>{' '}
      <span>
        {resolved.reason === undefined
          ? t('imageEnhancement.composition.status.noReason')
          : reasonText(resolved.reason, resolved.channel, props.toleranceSeconds)}
      </span>
    </p>
  );
}

function RoleSection(props: RoleSectionProps) {
  const { role, draft, siblings, resolution, problems, operations, names, catalog, nextKey, toleranceSeconds, roleLabel } = props;
  const { t, formatDateTime, formatNumber } = useI18n();
  const reasonText = useReasonText();
  const recipeProblem = useRecipeProblemText();
  const selectId = useId();
  const bodyId = useId();
  const [shown, setShown] = useState(false);
  const { channel, steps } = draft.roles[role];
  const found = (siblings.data?.items ?? []).filter((sibling) => sibling.channel !== null);
  const optionText = (sibling: ScanSibling): string => {
    const channelName = sibling.channel ?? '';
    const base = t('imageEnhancement.composition.roles.option', {
      channel: channelName,
      time: formatDateTime(new Date(sibling.time), 'utc'),
      size:
        sibling.widthPx !== null && sibling.heightPx !== null
          ? `${formatNumber(sibling.widthPx)} × ${formatNumber(sibling.heightPx)} px`
          : t('imageEnhancement.save.unknown'),
    });
    const marked = sibling.anchor ? `${base} · ${t('imageEnhancement.composition.roles.thisImage')}` : base;
    if (sibling.usable) return sibling.coverageKnown === true ? `${marked} · ${t('imageEnhancement.composition.roles.incompleteKnown')}` : marked;
    return `${marked} · ${sibling.reason === null ? t('imageEnhancement.composition.roles.unusable') : reasonText(sibling.reason, channelName, toleranceSeconds)}`;
  };
  const known = found.some((sibling) => sibling.channel === channel);
  const mine = problems.roles[role];
  const stageProblems = sortProblems(mine.chain);
  const open = shown || mine.chain.length > 0;
  const resolved = resolution.status === 'success' ? resolvedRole(resolution.data, role) : null;
  const label = roleLabel(role);
  const labels: ChainLabels = {
    title: t('imageEnhancement.composition.stage.roleTitle', { role: label }),
    subtitle: t('imageEnhancement.composition.stage.roleSubtitle', { used: steps.length, max: operations.maxSteps }),
    operation: t('imageEnhancement.composition.stage.operation', { stage: label }),
    add: t('imageEnhancement.composition.stage.add', { stage: label }),
    reset: t('imageEnhancement.composition.stage.reset'),
    emptyTitle: t('imageEnhancement.composition.stage.emptyTitle'),
    emptyText: t('imageEnhancement.composition.stage.roleEmptyText'),
  };
  const serverReason = mine.source === null ? null : reasonText(mine.source, channel, toleranceSeconds);
  const channelProblem = mine.channel === null ? undefined : recipeProblem(mine.channel);
  return (
    <section className="composition-role" aria-labelledby={`${selectId}-title`} data-role={role}>
      <h3 id={`${selectId}-title`} className="enhance-tables-subtitle">
        {label}
      </h3>
      <Field label={t('imageEnhancement.composition.roles.channel', { role: label })} error={channelProblem}>
        {(control) => (
          <Select
            id={control.id}
            aria-describedby={control['aria-describedby']}
            aria-invalid={control['aria-invalid']}
            value={channel}
            onChange={(event) => {
              props.onChannel(role, event.target.value);
            }}
          >
            <option value="">{t('imageEnhancement.composition.roles.choose')}</option>
            {found.map((sibling) => (
              <option key={sibling.id} value={sibling.channel ?? ''} disabled={!sibling.usable && sibling.channel !== channel}>
                {optionText(sibling)}
              </option>
            ))}
            {channel !== '' && !known && (
              <option value={channel}>{t('imageEnhancement.composition.roles.notInScan', { channel })}</option>
            )}
          </Select>
        )}
      </Field>
      {channel === '' ? (
        <p className="composition-status" data-status="unset">
          {t('imageEnhancement.composition.status.unset')}
        </p>
      ) : resolved !== null ? (
        <Status resolved={resolved} role={role} props={props} />
      ) : resolution.status === 'error' ? null : (
        <p className="composition-status" data-status="looking" role="status">
          {t('imageEnhancement.composition.status.looking')}
        </p>
      )}
      {serverReason !== null && (
        <p className="field-error" role="alert" data-problem="source">
          {t('imageEnhancement.composition.roles.refusedBy', { reason: serverReason })}
        </p>
      )}
      {mine.other.map((problem) => (
        <p key={`${problem.field}:${problem.code}`} className="field-error" role="alert">
          {recipeProblem(problem)}
        </p>
      ))}
      {isInfrared(channel) && <p className="enhance-note">{t('imageEnhancement.composition.roles.infrared')}</p>}
      <Button
        size="small"
        aria-expanded={open}
        aria-controls={bodyId}
        onClick={() => {
          setShown(!open);
        }}
      >
        <Icon icon={open ? ChevronUp : ChevronDown} />
        {t('imageEnhancement.composition.stage.adjust', { role: label })} · {t('imageEnhancement.composition.stage.stepCount', { count: steps.length })}
      </Button>
      <div id={bodyId} hidden={!open}>
        {open && (
          <ChainEditor
            operations={allowedOperations(operations.operations, ROLE_OPERATIONS)}
            maxSteps={operations.maxSteps}
            steps={steps}
            onChange={(next) => {
              props.onSteps(role, next);
            }}
            nextKey={nextKey}
            serverProblems={stageProblems}
            names={names}
            catalog={catalog}
            labels={labels}
          />
        )}
      </div>
    </section>
  );
}

/**
 * The three roles of a composition (task 104): the channel each is made from, chosen from the originals of the scan, the
 * file the scan gives it (or the reason there is none: it is never hidden), and its own steps. The final steps follow.
 */
export function CompositionRoles(props: CompositionRolesProps) {
  const { t } = useI18n();
  const { siblings, resolution, draft, operations, names, catalog, nextKey, problems } = props;
  const finishId = useId();
  const [shown, setShown] = useState(false);
  const open = shown || problems.finish.length > 0;
  const labels: ChainLabels = {
    title: t('imageEnhancement.composition.stage.finishTitle'),
    subtitle: t('imageEnhancement.composition.stage.finishSubtitle', { used: draft.finish.length, max: operations.maxSteps }),
    operation: t('imageEnhancement.composition.stage.operation', { stage: t('imageEnhancement.composition.stage.finishName') }),
    add: t('imageEnhancement.composition.stage.add', { stage: t('imageEnhancement.composition.stage.finishName') }),
    reset: t('imageEnhancement.composition.stage.reset'),
    emptyTitle: t('imageEnhancement.composition.stage.emptyTitle'),
    emptyText: t('imageEnhancement.composition.stage.finishEmptyText'),
  };
  let list;
  if (siblings.status === 'error' && siblings.data === null) {
    list = <ErrorBlock error={siblings.error} onRetry={siblings.reload} />;
  } else if (siblings.data === null) {
    list = <LoadingIndicator />;
  } else {
    list = (
      <>
        {siblings.data.items.length === 0 && <Alert tone="attention">{t('imageEnhancement.composition.roles.noSiblings')}</Alert>}
        {resolution.status === 'error' && <ErrorBlock error={resolution.error} onRetry={resolution.reload} />}
        {ROLES.map((role) => (
          <RoleSection key={role} {...props} role={role} />
        ))}
      </>
    );
  }
  const anyProblem = ROLES.some((role) => roleHasProblems(problems, role));
  return (
    <Card>
      <CardHeader
        title={t('imageEnhancement.composition.roles.title')}
        subtitle={t('imageEnhancement.composition.roles.subtitle', { seconds: props.toleranceSeconds })}
      />
      <CardBody>
        <div className="composition-roles" aria-busy={resolution.status === 'loading'} data-problems={anyProblem ? 'true' : undefined}>
          {list}
          <section className="composition-role" aria-label={t('imageEnhancement.composition.stage.finishTitle')} data-role="finish">
            <Button
              size="small"
              aria-expanded={open}
              aria-controls={finishId}
              onClick={() => {
                setShown(!open);
              }}
            >
              <Icon icon={open ? ChevronUp : ChevronDown} />
              {t('imageEnhancement.composition.stage.adjustFinish')} · {t('imageEnhancement.composition.stage.stepCount', { count: draft.finish.length })}
            </Button>
            <div id={finishId} hidden={!open}>
              {open && (
                <ChainEditor
                  operations={allowedOperations(operations.operations, FINISH_OPERATIONS)}
                  maxSteps={operations.maxSteps}
                  steps={draft.finish}
                  onChange={(next) => {
                    props.onSteps('finish', next);
                  }}
                  nextKey={nextKey}
                  serverProblems={sortProblems(problems.finish)}
                  names={names}
                  catalog={catalog}
                  labels={labels}
                />
              )}
            </div>
          </section>
        </div>
      </CardBody>
    </Card>
  );
}
