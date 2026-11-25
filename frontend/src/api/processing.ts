// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The processing history (task 106): the derived versions made from an original, each with its chain
 * (operations, versions and parameters) or recipe, its parents, its date and the software version that made
 * it; a chain applied again to another original; and the deletion of a derived version. The shapes are
 * those of `crates/swr-api/src/processing.rs`.
 */
import type { ApiClient, RequestOptions } from './client';
import { isSavedEnhancement, type ChainStep, type SavedEnhancement } from './enhancement';

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;
type Requester = Pick<ApiClient, 'request'>;
type Json = Readonly<Record<string, unknown>>;

/** A parent of a processed version: the role of a composition or the slot of a composite is empty for a chain. */
export interface ProcessingParent {
  readonly role?: string | undefined;
  readonly id: string;
  /** The original is still in the index. */
  readonly available: boolean;
}

/** One derived version in the history of an original. */
export interface ProcessingEntry {
  readonly id: string;
  readonly kind: 'chain' | 'composition' | 'composite';
  /** The steps with their versions and parameters; empty for a recipe. */
  readonly chain: readonly ChainStep[];
  readonly recipe?: Readonly<Record<string, unknown>> | undefined;
  readonly createdAt: string;
  readonly softwareVersion: string;
  readonly parents: readonly ProcessingParent[];
  /** This build can apply the chain again: every operation and version is known. */
  readonly reapplicable: boolean;
}

export interface ProcessingHistory {
  readonly items: readonly ProcessingEntry[];
}

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isStep(value: unknown): value is ChainStep {
  return (
    isObject(value) &&
    typeof value['id'] === 'string' &&
    typeof value['version'] === 'number' &&
    isObject(value['parameters'])
  );
}

function isParent(value: unknown): value is ProcessingParent {
  return (
    isObject(value) &&
    typeof value['id'] === 'string' &&
    typeof value['available'] === 'boolean' &&
    (value['role'] === undefined || typeof value['role'] === 'string')
  );
}

export function isProcessingEntry(value: unknown): value is ProcessingEntry {
  return (
    isObject(value) &&
    typeof value['id'] === 'string' &&
    (value['kind'] === 'chain' || value['kind'] === 'composition' || value['kind'] === 'composite') &&
    Array.isArray(value['chain']) &&
    value['chain'].every(isStep) &&
    (value['recipe'] === undefined || isObject(value['recipe'])) &&
    typeof value['createdAt'] === 'string' &&
    typeof value['softwareVersion'] === 'string' &&
    Array.isArray(value['parents']) &&
    value['parents'].every(isParent) &&
    typeof value['reapplicable'] === 'boolean'
  );
}

export function isProcessingHistory(value: unknown): value is ProcessingHistory {
  return isObject(value) && Array.isArray(value['items']) && value['items'].every(isProcessingEntry);
}

const isNothing = (value: unknown): value is null => value === null;

function productPath(id: string): string {
  return `/api/v1/products/${encodeURIComponent(id)}`;
}

/** `GET /api/v1/products/{id}/processing`: the versions made from the original, oldest first. */
export function getProcessingHistory(client: Requester, id: string, options?: Options): Promise<ProcessingHistory> {
  return client.request(`${productPath(id)}/processing`, isProcessingHistory, options);
}

/**
 * `GET /api/v1/products/{id}/processing/{version}`: the record of one version made from the original `id` (task 273:
 * what the editor is prefilled from). `image.version_not_found` (404) for a version without a record, one made before
 * the records existed included.
 */
export function getProcessingOf(client: Requester, id: string, version: string, options?: Options): Promise<ProcessingEntry> {
  return client.request(`${productPath(id)}/processing/${encodeURIComponent(version)}`, isProcessingEntry, options);
}

/**
 * `POST /api/v1/products/{id}/processing/{version}/reapply`: applies the chain recorded for `version` to the
 * original `id`. `image.invalid_chain` (400) names the step that is no longer available, `image.not_a_chain`
 * (400) refuses a recipe.
 */
export function reapplyProcessing(
  client: Requester,
  id: string,
  version: string,
  options?: Options,
): Promise<SavedEnhancement> {
  return client.request(`${productPath(id)}/processing/${encodeURIComponent(version)}/reapply`, isSavedEnhancement, {
    ...options,
    method: 'POST',
    timeoutMs: options?.timeoutMs ?? 120_000,
  });
}

/** `DELETE /api/v1/products/{id}/enhancements/{version}`: `204`. An original is refused (`image.not_a_derived_version`). */
export function deleteDerivedVersion(client: Requester, id: string, version: string, options?: Options): Promise<null> {
  return client.request(`${productPath(id)}/enhancements/${encodeURIComponent(version)}`, isNothing, {
    ...options,
    method: 'DELETE',
  });
}

/**
 * `DELETE /api/v1/products/{id}` (task 294): deletes the stored image, the versions made from it, its files and its
 * caches: `204`. An image still being received is `409 image.in_progress`.
 */
export function deleteProduct(client: Requester, id: string, options?: Options): Promise<null> {
  return client.request(productPath(id), isNothing, { ...options, method: 'DELETE' });
}
