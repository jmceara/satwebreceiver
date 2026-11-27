// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useId, useState } from "react";

import { api } from "../../api";
import type { RecoveryApi, RecoveryReport } from "../../api/recovery";
import { recoveryApi } from "../../api/recovery";
import { useRequest } from "../../api/useRequest";
import { Can } from "../../app/permissions";
import { Alert } from "../../components/Alert";
import { Button } from "../../components/Button";
import { Card } from "../../components/Card";
import { CardBody } from "../../components/CardBody";
import { CardHeader } from "../../components/CardHeader";
import { ErrorBlock } from "../../components/ErrorBlock";
import { useI18n } from "../../i18n/useI18n";

export const APPLICATION_RECOVERY: RecoveryApi = recoveryApi(api);

/**
 * The report of a recovery after an unexpected shutdown (task 158), on the Dashboard until it is
 * acknowledged: a persistent inline alert with the summary, the details in a card (each check,
 * each file handled, each state restored or not) and the acknowledgement. Nothing is shown after
 * a clean start, and nothing while the list cannot be read (the system state still says
 * `Warning` with its reason).
 */
export function RecoveryNotice({
  services = APPLICATION_RECOVERY,
}: {
  readonly services?: RecoveryApi | undefined;
}) {
  const load = useCallback(
    (signal: AbortSignal) => services.getRecovery({ signal }),
    [services],
  );
  const request = useRequest(load);
  if (request.status !== "success" || request.data.reports.length === 0)
    return null;
  return (
    <>
      {request.data.reports.map((report) => (
        <ReportNotice
          key={report.id}
          report={report}
          services={services}
          onAcknowledged={request.reload}
        />
      ))}
    </>
  );
}

function ReportNotice({
  report,
  services,
  onAcknowledged,
}: {
  readonly report: RecoveryReport;
  readonly services: RecoveryApi;
  readonly onAcknowledged: () => void;
}) {
  const i18n = useI18n();
  const { t, formatDateTime } = i18n;
  const detailsId = useId();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const acknowledge = () => {
    setBusy(true);
    setError(null);
    services.acknowledgeRecovery(report.id).then(
      () => {
        setBusy(false);
        onAcknowledged();
      },
      (failure: unknown) => {
        setBusy(false);
        setError(failure);
      },
    );
  };

  const when = formatDateTime(new Date(report.detectedAt), "utc");
  const handled = report.files.length + report.filesNotListed;
  const restored = report.states.filter((state) => state.restored).length;

  return (
    <section className="recovery-notice" aria-label={t("recovery.title")}>
      <Alert
        tone={report.problems ? "error" : "attention"}
        title={t("recovery.title")}
      >
        <p>{t("recovery.summary", { time: when })}</p>
        <p>
          {report.problems
            ? t("recovery.withProblems")
            : t("recovery.withoutProblems")}{" "}
          {t("recovery.counts", {
            files: handled,
            restored,
            states: report.states.length,
          })}
        </p>
        <div className="recovery-actions">
          <Button
            size="small"
            aria-expanded={open}
            aria-controls={detailsId}
            onClick={() => {
              setOpen(!open);
            }}
          >
            {open ? t("recovery.hideDetails") : t("recovery.showDetails")}
          </Button>
          <Can permission="pipelines.control">
            <Button
              size="small"
              variant="primary"
              disabled={busy}
              onClick={acknowledge}
            >
              {t("recovery.acknowledge")}
            </Button>
          </Can>
        </div>
      </Alert>
      {error !== null && <ErrorBlock error={error} />}
      {open && (
        <div id={detailsId}>
          <Card>
            <CardHeader title={t("recovery.detailsTitle")} level={3} />
            <CardBody>
              <dl className="recovery-facts">
                <dt>{t("recovery.previousRun")}</dt>
                <dd>
                  {report.previousStartedAt === null
                    ? t("recovery.unknown")
                    : formatDateTime(new Date(report.previousStartedAt), "utc")}
                  {report.previousVersion !== null &&
                    ` · ${report.previousVersion}`}
                </dd>
                <dt>{t("recovery.resume")}</dt>
                <dd>
                  {t(`recovery.decision.${report.resume.decision}`, {
                    count: report.resume.crashCount ?? 0,
                    minutes: report.resume.crashWindowMinutes ?? 0,
                  })}
                </dd>
              </dl>
              <h4 className="recovery-heading">{t("recovery.checksTitle")}</h4>
              <ul className="recovery-list">
                {report.checks.map((check) => (
                  <li key={check.subject}>
                    <strong>{t(`recovery.subject.${check.subject}`)}</strong>
                    {": "}
                    {t(`recovery.outcome.${check.outcome}`)}
                    {check.detail !== "" && (
                      <span className="recovery-detail"> — {check.detail}</span>
                    )}
                  </li>
                ))}
              </ul>
              <h4 className="recovery-heading">{t("recovery.filesTitle")}</h4>
              {handled === 0 ? (
                <p className="recovery-detail">{t("recovery.noFiles")}</p>
              ) : (
                <ul className="recovery-list">
                  {report.files.map((file, index) => (
                    <li
                      key={`${file.participant}-${file.path}-${String(index)}`}
                    >
                      <code>{file.path}</code> ·{" "}
                      {t(`recovery.action.${file.action}`)}
                      {file.detail !== "" && (
                        <span className="recovery-detail">
                          {" "}
                          — {file.detail}
                        </span>
                      )}
                    </li>
                  ))}
                  {report.filesNotListed > 0 && (
                    <li className="recovery-detail">
                      {t("recovery.filesNotListed", {
                        count: report.filesNotListed,
                      })}
                    </li>
                  )}
                </ul>
              )}
              <h4 className="recovery-heading">{t("recovery.statesTitle")}</h4>
              {report.states.length === 0 ? (
                <p className="recovery-detail">{t("recovery.noStates")}</p>
              ) : (
                <ul className="recovery-list">
                  {report.states.map((state) => (
                    <li key={`${state.participant}-${state.subject}`}>
                      <strong>{state.subject}</strong> ({state.participant}) ·{" "}
                      {state.restored
                        ? t("recovery.stateRestored")
                        : t("recovery.stateNotRestored", {
                            reason: state.reason ?? t("recovery.unknown"),
                          })}
                    </li>
                  ))}
                </ul>
              )}
            </CardBody>
          </Card>
        </div>
      )}
    </section>
  );
}
