// SPDX-License-Identifier: GPL-3.0-or-later

import { renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { phoneAddress, usePhoneAddress, type PhoneAddressApi } from './phoneAddress';

const plain = { origin: 'http://192.0.2.7:8790', protocol: 'http:', hostname: '192.0.2.7' };
const https = { origin: 'https://192.0.2.7:8790', protocol: 'https:', hostname: '192.0.2.7' };

describe('the address of the station for a phone', () => {
  it('is the HTTPS port of the station when the page is by plain HTTP', () => {
    expect(phoneAddress({ https: 'off', phonePort: 8791 }, plain)).toEqual({ known: true, origin: 'https://192.0.2.7:8791', elsewhere: true, secure: true, warns: true });
    expect(phoneAddress({ https: 'off', phonePort: 443 }, plain).origin).toBe('https://192.0.2.7');
  });

  it('is this page, without sensors, when there is no such port', () => {
    expect(phoneAddress({ https: 'off', phonePort: null }, plain)).toEqual({ known: true, origin: plain.origin, elsewhere: false, secure: false, warns: false });
    expect(phoneAddress({ https: 'off' }, plain).secure).toBe(false);
    expect(phoneAddress(null, plain).known).toBe(false);
  });

  it('stays on a page the browser already takes as secure', () => {
    expect(phoneAddress({ https: 'off', phonePort: 8791 }, plain, true).elsewhere).toBe(false);
  });

  it('is this page by HTTPS, with a warning only for a certificate of the station', () => {
    expect(phoneAddress({ https: 'generated' }, https)).toEqual({ known: true, origin: https.origin, elsewhere: false, secure: true, warns: true });
    expect(phoneAddress({ https: 'files' }, https).warns).toBe(false);
  });

  it('treats a station that does not answer as one without another address', async () => {
    const api: PhoneAddressApi = { getStationCertificate: vi.fn(() => Promise.reject(new Error('no answer'))) };
    const { result } = renderHook(() => usePhoneAddress(api));
    await waitFor(() => {
      expect(result.current.known).toBe(true);
    });
    expect(result.current.elsewhere).toBe(false);
  });
});
