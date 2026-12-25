// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import type { ApiClient } from '../api/client';

export type PhoneAddressApi = Pick<ApiClient, 'getStationCertificate'>;

/** The address of the station for a phone, whose browser gives its compass and its tilt only by HTTPS (ADR-047). */
export interface PhoneAddress {
  /** The station answered, or did not: until then nothing is said about the address. */
  readonly known: boolean;
  /** The origin a phone opens: the HTTPS one of the station, or the one of this page. */
  readonly origin: string;
  /** This page is by plain HTTP and the phone has another address. */
  readonly elsewhere: boolean;
  /** The phone reads the sensors there. */
  readonly secure: boolean;
  /** The station made the certificate, which no phone knows: the phone shows a warning first. */
  readonly warns: boolean;
}

/** `secureContext`: the browser already takes the page as secure (a page of this computer), and there is nowhere else to send it. */
export function phoneAddress(answer: { readonly https: string; readonly phonePort?: number | null } | null, { origin, protocol, hostname }: Pick<Location, 'origin' | 'protocol' | 'hostname'>, secureContext = false): PhoneAddress {
  const known = answer !== null;
  if (protocol === 'https:') return { known, origin, elsewhere: false, secure: true, warns: answer?.https === 'generated' };
  const port = secureContext ? null : (answer?.phonePort ?? null);
  if (port === null) return { known, origin, elsewhere: false, secure: false, warns: false };
  return { known, origin: `https://${hostname}${port === 443 ? '' : `:${String(port)}`}`, elsewhere: true, secure: true, warns: true };
}

/** Asks the station once. One that does not answer has no other address. */
export function usePhoneAddress(api: PhoneAddressApi): PhoneAddress {
  const [answer, setAnswer] = useState<{ readonly https: string; readonly phonePort?: number | null } | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    api.getStationCertificate({ signal: controller.signal }).then(
      (certificate) => {
        if (!controller.signal.aborted) setAnswer(certificate);
      },
      () => {
        if (!controller.signal.aborted) setAnswer({ https: 'off' });
      },
    );
    return () => {
      controller.abort();
    };
  }, [api]);
  return phoneAddress(answer, window.location, window.isSecureContext);
}
