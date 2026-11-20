// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { CATALOGS } from '../i18n/catalog';
import { createTranslator } from '../i18n/translate';
import { ApiClientError, CLIENT_ERROR_CODES } from './errors';
import { presentApiError, presentStateReason } from './present';

const en = createTranslator({ language: 'en', development: false });
const pt = createTranslator({ language: 'pt-BR', development: false });

function apiError(init: Partial<ConstructorParameters<typeof ApiClientError>[0]> = {}) {
  return new ApiClientError({
    kind: 'api',
    code: 'api.not_found',
    message: 'Server English message',
    status: 404,
    errorClass: 'not_found',
    requestId: 'REQ1',
    ...init,
  });
}

describe('presentApiError', () => {
  it('translates a known code and carries the request identifier', () => {
    expect(presentApiError(apiError(), en)).toEqual({
      message: 'The requested item was not found.',
      requestId: 'REQ1',
      fields: {},
    });
    expect(presentApiError(apiError(), pt).message).toBe('O item solicitado não foi encontrado.');
  });

  it('falls back to the text of the error class when the code has none', () => {
    const presented = presentApiError(apiError({ code: 'storage.unheard_of', errorClass: 'conflict' }), en);
    expect(presented.message).toBe('The item was changed by someone else. Reload and try again.');
  });

  it('uses the backend message only when neither the code nor the class has a text', () => {
    const presented = presentApiError(apiError({ code: 'x.new_code', errorClass: 'brand_new_class' }), en);
    expect(presented.message).toBe('Server English message');
  });

  it('uses the generic text when nothing else is available', () => {
    expect(presentApiError(apiError({ code: 'x.new_code', errorClass: null, message: ' ' }), pt).message).toBe(
      'Algo deu errado. Tente novamente.',
    );
    expect(presentApiError(new Error('boom at /srv/app.js'), en)).toEqual({
      message: 'Something went wrong. Try again.',
      requestId: null,
      fields: {},
    });
  });

  it('shows distinct messages for a server error, a network failure and a timeout', () => {
    const server = presentApiError(
      apiError({ code: 'api.internal_error', errorClass: 'internal', status: 500, message: 'cause: db locked' }),
      en,
    ).message;
    const network = presentApiError(
      new ApiClientError({ kind: 'network', code: CLIENT_ERROR_CODES.network, message: 'fetch failed: ECONNREFUSED', status: null }),
      en,
    );
    const timeout = presentApiError(
      new ApiClientError({ kind: 'timeout', code: CLIENT_ERROR_CODES.timeout, message: 'timed out after 15000 ms', status: null }),
      en,
    );
    expect(new Set([server, network.message, timeout.message]).size).toBe(3);
    expect(network.message).toContain('could not be reached');
    expect(timeout.message).toContain('did not answer in time');
    // No internal detail, and no request identifier when no answer arrived.
    for (const text of [server, network.message, timeout.message]) {
      expect(text).not.toMatch(/ECONNREFUSED|db locked|15000/);
    }
    expect(network.requestId).toBeNull();
  });

  it('never shows the English text of the client\'s own errors', () => {
    const presented = presentApiError(
      new ApiClientError({ kind: 'malformed', code: 'client.something_new', message: 'developer detail', status: 502 }),
      en,
    );
    expect(presented.message).toBe('Something went wrong. Try again.');
  });

  it('presents one translated problem per field, the first of each', () => {
    const presented = presentApiError(
      apiError({
        code: 'config.invalid_value',
        errorClass: 'invalid_input',
        status: 400,
        fields: [
          { field: 'sampleRateSps', code: 'config.out_of_range', message: 'ignored english' },
          { field: 'sampleRateSps', code: 'config.invalid_value', message: 'second problem' },
          { field: 'gain', code: 'config.unlisted', message: 'Gain is not supported' },
        ],
      }),
      en,
    );
    expect(presented.fields).toEqual({
      sampleRateSps: 'The value is outside the allowed range.',
      gain: 'Gain is not supported',
    });
  });
});

describe('presentStateReason', () => {
  it('translates the code or falls back to the backend text', () => {
    expect(presentStateReason({ code: 'api.not_implemented', message: 'x' }, en)).toBe(
      'This function is not available in this version.',
    );
    expect(presentStateReason({ code: 'sdr.device_lost', message: 'Device lost' }, en)).toBe('Device lost');
  });

  it('explains the loopback fallback while authentication is not active, in both languages (task 116)', () => {
    const reason = { code: 'network.remote_requires_authentication', message: 'Listening on loopback only.' };
    expect(presentStateReason(reason, en)).toMatch(/listens on this computer only/);
    expect(presentStateReason(reason, pt)).toMatch(/escuta somente neste computador/);
  });
});

describe('authentication errors', () => {
  it('have a text in both languages for every code of the sign-in and password contract', () => {
    for (const code of [
      'auth.sign_in_failed',
      'auth.invalid_request',
      'auth.busy',
      'auth.unavailable',
      'auth.not_authenticated',
      'auth.current_password_incorrect',
      'auth.password_policy',
      'auth.password_too_short',
      'auth.password_too_long',
      'auth.password_same_as_user_name',
    ]) {
      expect(CATALOGS.en.has(`errors.${code}`), code).toBe(true);
      expect(CATALOGS['pt-BR'].has(`errors.${code}`), code).toBe(true);
    }
  });
});

describe('error texts', () => {
  it('exist in both languages for every code of the client and every error class', () => {
    for (const code of Object.values(CLIENT_ERROR_CODES)) {
      if (code === CLIENT_ERROR_CODES.aborted) continue;
      expect(CATALOGS.en.has(`errors.${code}`), code).toBe(true);
      expect(CATALOGS['pt-BR'].has(`errors.${code}`), code).toBe(true);
    }
    for (const errorClass of [
      'invalid_input',
      'not_authenticated',
      'not_permitted',
      'not_found',
      'conflict',
      'unsupported',
      'resource_limit_exceeded',
      'internal',
      'not_implemented',
      'temporarily_unavailable',
    ]) {
      expect(CATALOGS.en.has(`errorClasses.${errorClass}`), errorClass).toBe(true);
    }
  });
});
