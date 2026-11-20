// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { OrbitalFormat, OrbitalUploadResult } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Select } from '../../components/Select';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useCommand } from '../spectrum/useCommand';
import { IgnoredNote, RejectedList, StoredList } from './OrbitReports';
import { UPLOAD_ACCEPT, UPLOAD_FORMATS, fitsUpload, formatOfFile } from './orbitModel';

export type OrbitUploadApi = Pick<ApiClient, 'uploadOrbital'>;

/** The upload of a file of orbital elements: works with no network, the file is read in the browser. */
export function OrbitUpload({ api, onStored }: { readonly api: OrbitUploadApi; readonly onStored: () => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const [file, setFile] = useState<File | null>(null);
  const [format, setFormat] = useState<OrbitalFormat>('tle');
  const [problem, setProblem] = useState<string | null>(null);
  const [result, setResult] = useState<OrbitalUploadResult | null>(null);
  // A new key empties the file input after an upload.
  const [inputKey, setInputKey] = useState(0);
  const upload = useCommand(async (chosen: File, chosenFormat: OrbitalFormat) => {
    const text = await chosen.text();
    return api.uploadOrbital({ format: chosenFormat, text });
  });

  const choose = (chosen: File | null) => {
    setResult(null);
    if (chosen === null) {
      setFile(null);
      setProblem(null);
      return;
    }
    if (!fitsUpload(chosen.size)) {
      // Refused here, before any request: the server accepts at most 64 KiB, the text included.
      setFile(null);
      setProblem(t('antennaAlignment.orbit.upload.tooLarge'));
      return;
    }
    setProblem(null);
    setFile(chosen);
    setFormat(formatOfFile(chosen.name));
  };

  const submit = () => {
    if (file === null) return;
    setResult(null);
    void upload.run(file, format).then((answer) => {
      if (answer !== null) {
        setResult(answer);
        setFile(null);
        setInputKey((key) => key + 1);
        onStored();
      }
    });
  };

  const failure = upload.error === null ? null : presentApiError(upload.error, i18n);

  return (
    <Card>
      <CardHeader title={t('antennaAlignment.orbit.upload.title')} />
      <CardBody>
        <p>{t('antennaAlignment.orbit.upload.intro')}</p>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
          noValidate
        >
          <FormGrid>
            <Field
              label={t('antennaAlignment.orbit.upload.file')}
              help={t('antennaAlignment.orbit.upload.fileHelp')}
              error={problem ?? undefined}
            >
              {(control) => (
                <input
                  key={inputKey}
                  id={control.id}
                  aria-describedby={control['aria-describedby']}
                  aria-invalid={control['aria-invalid']}
                  className="input orbit-file"
                  type="file"
                  accept={UPLOAD_ACCEPT}
                  onChange={(event) => {
                    choose(event.target.files?.[0] ?? null);
                  }}
                />
              )}
            </Field>
            <Field label={t('antennaAlignment.orbit.upload.format')}>
              {(control) => (
                <Select
                  {...control}
                  value={format}
                  onChange={(event) => {
                    setFormat(event.target.value as OrbitalFormat);
                  }}
                >
                  {UPLOAD_FORMATS.map((value) => (
                    <option key={value} value={value}>
                      {t(`antennaAlignment.orbit.source.formats.${value}` as TranslationKey)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          </FormGrid>
          <div className="form-actions">
            <Button variant="primary" type="submit" disabled={file === null || upload.pending}>
              {upload.pending ? t('antennaAlignment.orbit.upload.uploading') : t('antennaAlignment.orbit.upload.button')}
            </Button>
          </div>
        </form>
        {failure !== null && (
          <Alert tone="error" title={t('antennaAlignment.orbit.upload.failedTitle')}>
            {failure.message}
            {failure.requestId !== null && <> {t('errorBlock.requestId', { id: failure.requestId })}</>}
          </Alert>
        )}
        {result !== null && (
          <section aria-labelledby="orbit-upload-result" className="orbit-block" data-testid="orbit-upload-result">
            <h3 id="orbit-upload-result" className="orbit-subheading">
              {t('antennaAlignment.orbit.upload.resultTitle')}
            </h3>
            <StoredList items={result.stored} emptyText={t('antennaAlignment.orbit.upload.storedNone')} />
            <IgnoredNote count={result.ignored} />
            <RejectedList items={result.rejected} />
          </section>
        )}
      </CardBody>
    </Card>
  );
}
