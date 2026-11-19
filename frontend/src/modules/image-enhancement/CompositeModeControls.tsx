// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { CompositeLimits, CompositeMode, LayerKey, ModeProblems } from '../../api/composite';
import type { FieldProblem } from '../../api/types';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { decimalsOf, toDisplay } from './chain';
import { ELEVATION_SCALE, MAX_TOLERANCE, OPACITY_SCALE, isColourText, keyOfType, modeProblems, type ModeProblem } from './composite';
import { useCompositeProblemText } from './compositeText';
import { ScaledInteger, type IntegerDescriptor } from './ParameterField';

interface NumberProps {
  readonly label: string;
  readonly descriptor: IntegerDescriptor;
  readonly value: number;
  readonly onChange: (value: number) => void;
  /** What the browser finds wrong with the value. */
  readonly local: ModeProblem | undefined;
  /** What the server said is wrong with it. */
  readonly server: string | undefined;
  readonly help?: string | undefined;
}

/** A slider and a number box for a value the server holds as an integer (hundredths of a percent, tenths of a degree). */
function ModeNumber({ label, descriptor, value, onChange, local, server, help }: NumberProps) {
  const { t, formatNumber } = useI18n();
  const [notANumber, setNotANumber] = useState(false);
  const decimals = decimalsOf(descriptor.scale);
  const show = (n: number) =>
    formatNumber(toDisplay(n, descriptor.scale), {
      minimumFractionDigits: decimals,
      maximumFractionDigits: decimals,
    });
  let error = server;
  if (error === undefined && notANumber) error = t('imageEnhancement.problem.notANumber');
  if (error === undefined && local === 'range')
    error = t('imageEnhancement.problem.range', {
      min: show(descriptor.min),
      max: show(descriptor.max),
    });
  if (error === undefined && local === 'order') error = t('imageEnhancement.composite.problem.twilightOrder');
  const fullLabel = descriptor.unit === '' ? label : `${label} (${descriptor.unit})`;
  return (
    <Field label={fullLabel} help={help} error={error}>
      {(control) => (
        <ScaledInteger descriptor={descriptor} value={value} onChange={onChange} label={label} control={control} onDraft={setNotANumber} />
      )}
    </Field>
  );
}

interface ModeControlsProps {
  readonly mode: CompositeMode;
  readonly limits: CompositeLimits;
  readonly onChange: (mode: CompositeMode) => void;
  /** What the server said is wrong with each control. */
  readonly problems: ModeProblems;
  /** The mode is not the one the recipe came with: its note and its credit describe the recipe as the server gave it. */
  readonly changed: boolean;
  /** Puts the mode of the recipe back. */
  readonly onReset: () => void;
}

const integer = (name: string, min: number, max: number, scale: number, unit: string): IntegerDescriptor => ({
  name,
  type: 'integer',
  min,
  max,
  default: min,
  scale,
  unit,
});

/**
 * The mode of the recipe chosen (task 247), the only part of a recipe the operator changes here: the opacity of a blend, the key
 * of a layer, the twilight band of a day/night merge. The renditions the recipe lays over each other are not edited. Each
 * control shows what the browser finds wrong with its value and, next to it, what the server refused.
 */
export function CompositeModeControls({ mode, limits, onChange, problems, changed, onReset }: ModeControlsProps) {
  const { t, formatNumber } = useI18n();
  const problemText = useCompositeProblemText();
  const local = modeProblems(mode, limits);
  const said = (problem: FieldProblem | null): string | undefined => (problem === null ? undefined : problemText(problem));
  const orderSaid = problems.other.find((problem) => problem.field === 'mode' && problem.code === 'invalid_combination');
  const others = problems.other.filter((problem) => problem !== orderSaid);
  let controls;
  let help: string;
  if (mode.type === 'blend') {
    help = t('imageEnhancement.composite.mode.blendHelp');
    controls = (
      <ModeNumber
        label={t('imageEnhancement.composite.mode.opacity')}
        descriptor={integer('opacity', 0, limits.maxOpacity, OPACITY_SCALE, '%')}
        value={mode.opacity}
        onChange={(opacity) => {
          onChange({ type: 'blend', opacity });
        }}
        local={local.opacity}
        server={said(problems.opacity)}
        help={t('imageEnhancement.composite.mode.opacityHelp')}
      />
    );
  } else if (mode.type === 'layer') {
    help = t('imageEnhancement.composite.mode.layerHelp');
    const { key } = mode;
    const setKey = (next: LayerKey) => {
      onChange({ type: 'layer', key: next });
    };
    controls = (
      <>
        <Field label={t('imageEnhancement.composite.mode.key')} error={said(problems.key)}>
          {(control) => (
            <Select
              id={control.id}
              aria-describedby={control['aria-describedby']}
              aria-invalid={control['aria-invalid']}
              value={key.type}
              onChange={(event) => {
                setKey(keyOfType(event.target.value === 'colour' ? 'colour' : 'alpha', key));
              }}
            >
              <option value="alpha">{t('imageEnhancement.composite.mode.keyAlpha')}</option>
              <option value="colour">{t('imageEnhancement.composite.mode.keyColour')}</option>
            </Select>
          )}
        </Field>
        <p className="enhance-note">
          {t(key.type === 'alpha' ? 'imageEnhancement.composite.mode.keyAlphaHelp' : 'imageEnhancement.composite.mode.keyColourHelp')}
        </p>
        {key.type === 'colour' && (
          <>
            <Field
              label={t('imageEnhancement.composite.mode.colour')}
              help={t('imageEnhancement.composite.mode.colourHelp')}
              error={said(problems.colour) ?? (local.colour === undefined ? undefined : t('imageEnhancement.composite.problem.colour'))}
            >
              {(control) => (
                <div className="composite-colour">
                  <input
                    type="color"
                    className="composite-swatch"
                    aria-label={t('imageEnhancement.composite.mode.swatch')}
                    value={isColourText(key.colour) ? key.colour.toLowerCase() : '#000000'}
                    onChange={(event) => {
                      setKey({ ...key, colour: event.target.value });
                    }}
                  />
                  <Input
                    id={control.id}
                    aria-describedby={control['aria-describedby']}
                    aria-invalid={control['aria-invalid']}
                    className="composite-colour-text"
                    spellCheck={false}
                    autoCapitalize="off"
                    autoComplete="off"
                    maxLength={7}
                    value={key.colour}
                    onChange={(event) => {
                      setKey({ ...key, colour: event.target.value.trim() });
                    }}
                  />
                </div>
              )}
            </Field>
            <ModeNumber
              label={t('imageEnhancement.composite.mode.tolerance')}
              descriptor={integer('tolerance', 0, MAX_TOLERANCE, 1, '')}
              value={key.tolerance}
              onChange={(tolerance) => {
                setKey({ ...key, tolerance });
              }}
              local={local.tolerance}
              server={said(problems.tolerance)}
              help={t('imageEnhancement.composite.mode.toleranceHelp', {
                max: formatNumber(MAX_TOLERANCE),
              })}
            />
          </>
        )}
      </>
    );
  } else {
    help = t('imageEnhancement.composite.mode.dayNightHelp');
    const range = (name: string) => integer(name, limits.minElevationTenths, limits.maxElevationTenths, ELEVATION_SCALE, '°');
    controls = (
      <>
        <ModeNumber
          label={t('imageEnhancement.composite.mode.twilightLow')}
          descriptor={range('twilightLow')}
          value={mode.twilightLow}
          onChange={(twilightLow) => {
            onChange({ ...mode, twilightLow });
          }}
          local={local.twilightLow}
          server={said(problems.twilightLow)}
          help={t('imageEnhancement.composite.mode.twilightLowHelp')}
        />
        <ModeNumber
          label={t('imageEnhancement.composite.mode.twilightHigh')}
          descriptor={range('twilightHigh')}
          value={mode.twilightHigh}
          onChange={(twilightHigh) => {
            onChange({ ...mode, twilightHigh });
          }}
          local={local.twilightHigh}
          server={said(problems.twilightHigh) ?? said(orderSaid ?? null)}
          help={t('imageEnhancement.composite.mode.twilightHighHelp')}
        />
        <p className="enhance-note">{t('imageEnhancement.composite.mode.sunNote')}</p>
      </>
    );
  }
  return (
    <Card>
      <CardHeader title={t(`imageEnhancement.composite.mode.title.${mode.type}`)} subtitle={help} />
      <CardBody>
        <div className="composite-mode" data-mode={mode.type}>
          {controls}
          {changed && (
            <div className="composite-changed">
              <p className="enhance-note">{t('imageEnhancement.composite.mode.changed')}</p>
              <Button size="small" onClick={onReset}>
                {t('imageEnhancement.composite.mode.reset')}
              </Button>
            </div>
          )}
          {others.map((problem) => (
            <p key={`${problem.field}:${problem.code}`} className="field-error" role="alert">
              {problemText(problem)}
            </p>
          ))}
        </div>
      </CardBody>
    </Card>
  );
}
