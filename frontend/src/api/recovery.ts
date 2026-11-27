// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from "./client";

/** What a verification is about (task 158). */
export const RECOVERY_SUBJECTS = [
  "configuration",
  "database",
  "files",
] as const;
export type RecoverySubject = (typeof RECOVERY_SUBJECTS)[number];

/** The result of a verification. */
export const RECOVERY_OUTCOMES = [
  "passed",
  "recovered",
  "problems",
  "unavailable",
] as const;
export type RecoveryOutcome = (typeof RECOVERY_OUTCOMES)[number];

/** What was done with a file. */
export const RECOVERY_FILE_ACTIONS = [
  "removed",
  "keptIncomplete",
  "quarantined",
  "restored",
  "completed",
  "unresolved",
] as const;
export type RecoveryFileAction = (typeof RECOVERY_FILE_ACTIONS)[number];

/** Whether the operating state was resumed. */
export const RECOVERY_DECISIONS = [
  "resumed",
  "disabled",
  "crashLoop",
  "unavailable",
] as const;
export type RecoveryDecision = (typeof RECOVERY_DECISIONS)[number];

export interface RecoveryCheck {
  readonly subject: RecoverySubject;
  readonly outcome: RecoveryOutcome;
  readonly detail: string;
}

export interface RecoveryFile {
  readonly participant: string;
  readonly path: string;
  readonly action: RecoveryFileAction;
  readonly detail: string;
}

export interface RecoveryState {
  readonly participant: string;
  readonly subject: string;
  readonly intended: "running" | "stopped";
  readonly restored: boolean;
  readonly reason: string | null;
}

/** A report of a recovery after an unexpected shutdown, open until it is acknowledged. */
export interface RecoveryReport {
  readonly id: number;
  readonly detectedAt: string;
  readonly previousStartedAt: string | null;
  readonly previousVersion: string | null;
  /** Something needs attention: a check that did not pass, a file left undecided, a state not restored. */
  readonly problems: boolean;
  readonly checks: readonly RecoveryCheck[];
  readonly files: readonly RecoveryFile[];
  readonly filesNotListed: number;
  readonly resume: {
    readonly decision: RecoveryDecision;
    readonly crashCount: number | null;
    readonly crashWindowMinutes: number | null;
  };
  readonly states: readonly RecoveryState[];
}

/** `GET /api/v1/system/recovery`. */
export interface RecoveryList {
  readonly reports: readonly RecoveryReport[];
}

type Json = Record<string, unknown>;

const isObject = (value: unknown): value is Json =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === "string";
const isOptionalText = (value: unknown): value is string | null =>
  value === null || isText(value);
const isCount = (value: unknown): value is number =>
  typeof value === "number" && Number.isInteger(value) && value >= 0;
const isOneOf =
  <T extends string>(values: readonly T[]) =>
  (value: unknown): value is T =>
    typeof value === "string" && (values as readonly string[]).includes(value);
const isArrayOf = <T>(
  value: unknown,
  item: (entry: unknown) => entry is T,
): value is readonly T[] => Array.isArray(value) && value.every(item);

const isCheck = (value: unknown): value is RecoveryCheck =>
  isObject(value) &&
  isOneOf(RECOVERY_SUBJECTS)(value["subject"]) &&
  isOneOf(RECOVERY_OUTCOMES)(value["outcome"]) &&
  isText(value["detail"]);

const isFile = (value: unknown): value is RecoveryFile =>
  isObject(value) &&
  isText(value["participant"]) &&
  isText(value["path"]) &&
  isOneOf(RECOVERY_FILE_ACTIONS)(value["action"]) &&
  isText(value["detail"]);

const isState = (value: unknown): value is RecoveryState =>
  isObject(value) &&
  isText(value["participant"]) &&
  isText(value["subject"]) &&
  (value["intended"] === "running" || value["intended"] === "stopped") &&
  typeof value["restored"] === "boolean" &&
  isOptionalText(value["reason"]);

export function isRecoveryReport(value: unknown): value is RecoveryReport {
  if (!isObject(value)) return false;
  const resume = value["resume"];
  return (
    typeof value["id"] === "number" &&
    isText(value["detectedAt"]) &&
    isOptionalText(value["previousStartedAt"]) &&
    isOptionalText(value["previousVersion"]) &&
    typeof value["problems"] === "boolean" &&
    isArrayOf(value["checks"], isCheck) &&
    isArrayOf(value["files"], isFile) &&
    isCount(value["filesNotListed"]) &&
    isObject(resume) &&
    isOneOf(RECOVERY_DECISIONS)(resume["decision"]) &&
    (resume["crashCount"] === null || isCount(resume["crashCount"])) &&
    (resume["crashWindowMinutes"] === null ||
      isCount(resume["crashWindowMinutes"])) &&
    isArrayOf(value["states"], isState)
  );
}

export function isRecoveryList(value: unknown): value is RecoveryList {
  return isObject(value) && isArrayOf(value["reports"], isRecoveryReport);
}

const isNothing = (value: unknown): value is null => value === null;

/** The recovery resources the interface uses (`docs/modules/swr-api.md#recovery-reports`). */
export interface RecoveryApi {
  getRecovery: (options?: { signal?: AbortSignal }) => Promise<RecoveryList>;
  acknowledgeRecovery: (id: number) => Promise<null>;
}

const BASE = "/api/v1/system/recovery";

/** The recovery resources over a client. */
export function recoveryApi(client: Pick<ApiClient, "request">): RecoveryApi {
  const { request } = client;
  return {
    getRecovery: (options) => request(BASE, isRecoveryList, options),
    acknowledgeRecovery: (id) =>
      request(
        `${BASE}/${encodeURIComponent(String(id))}/acknowledge`,
        isNothing,
        { method: "POST" },
      ),
  };
}
