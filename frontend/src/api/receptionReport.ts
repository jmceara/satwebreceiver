// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Address of the validation report of a reception (task 310): one JSON file with what the station
 * knows of the pass (versions, receiver, predicted pass against the real one, link quality, products
 * with checksums, IQ recordings, warnings), without personal data, for the owner to hand over.
 */
export function validationReportUrl(receptionId: string): string {
  return `/api/v1/receptions/${encodeURIComponent(receptionId)}/validation-report`;
}
